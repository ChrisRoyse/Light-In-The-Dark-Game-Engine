//! Durable Loom materialization for structured domain constellations.

use std::collections::{BTreeMap, BTreeSet};

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::AsterVault;
use calyx_core::{CalyxError, Clock, CxId, Panel, Result, Seq, SlotId, SlotState, VaultStore};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::LoomStore;
use crate::abundance::{
    AbundanceReport, CeilingEstimate, NeffEstimate, cross_term_upper_bound, dda_signal_yield,
};
use crate::cross_term::CrossTermKind;
use crate::error::{
    CALYX_LOOM_DOMAIN_INVALID, CALYX_LOOM_SLOT_MISSING, CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH,
    loom_error,
};
use crate::materialization::{MaterializationPlan, plan_cross_terms_checked};
use crate::structured_report::{
    StructuredDomainLoomCommit, StructuredDomainLoomReport, decode_structured_domain_loom_report,
    normalize_domain, structured_loom_report_key,
};
use crate::structured_sketch::{SlotSketchInputShape, sketch_slot_vector};

const LEDGER_ACTOR: &str = "calyx-loom-structured-domain";
const DEFAULT_SKETCH_DIM: usize = 64;
const DEFAULT_PAIR_GAIN_BITS: f32 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredDomainLoomConfig {
    pub cache_capacity: usize,
    pub slot_sketch_dim: usize,
    pub pair_gain_bits: f32,
}

impl Default for StructuredDomainLoomConfig {
    fn default() -> Self {
        Self {
            cache_capacity: 4_096,
            slot_sketch_dim: DEFAULT_SKETCH_DIM,
            pair_gain_bits: DEFAULT_PAIR_GAIN_BITS,
        }
    }
}

pub fn materialize_structured_domain_loom<C>(
    vault: &AsterVault<C>,
    domain: &str,
    panel: &Panel,
    cx_ids: &[CxId],
    config: StructuredDomainLoomConfig,
) -> Result<StructuredDomainLoomCommit>
where
    C: Clock,
{
    validate_config(config)?;
    let domain = normalize_domain(domain)?;
    let active_slots = active_panel_slots(panel)?;
    ensure_unique_cx_ids(cx_ids)?;

    let snapshot = vault.latest_seq();
    let plan = structured_plan(&active_slots, config)?;
    let mut store = LoomStore::new(config.cache_capacity);
    let mut slot_shapes = BTreeMap::new();

    for cx_id in cx_ids {
        let cx = vault.get(*cx_id, snapshot)?;
        if cx.panel_version != panel.version {
            return Err(loom_error(
                CALYX_LOOM_DOMAIN_INVALID,
                format!(
                    "domain {domain} cx {cx_id} panel version {} does not match panel {}",
                    cx.panel_version, panel.version
                ),
            ));
        }
        let mut slots = BTreeMap::new();
        for (slot_id, slot_key) in &active_slots {
            let vector = cx.slots.get(slot_id).ok_or_else(|| {
                loom_error(
                    CALYX_LOOM_SLOT_MISSING,
                    format!("domain {domain} cx {cx_id} missing slot {slot_id}"),
                )
            })?;
            let (sketch, shape) =
                sketch_slot_vector(*slot_id, slot_key, vector, config.slot_sketch_dim)?;
            slot_shapes
                .entry(slot_id.to_string())
                .or_insert_with(|| shape.clone());
            slots.insert(*slot_id, sketch);
        }
        store.weave(*cx_id, &slots)?;
        store.materialize_plan(*cx_id, &slots, &plan)?;
        store.materialize_plan_all_entries(*cx_id, &slots, &plan)?;
    }

    let report = build_report(
        &domain,
        panel.version,
        snapshot,
        cx_ids,
        &plan,
        &store,
        config,
        slot_shapes,
    );
    let report_key = structured_loom_report_key(&domain, panel.version)?;
    let report_value = encode_report(&report)?;
    let xterm_rows = store.xterm_kv_rows()?;
    let sample_xterm_key = xterm_rows.first().map(|(key, _)| key.clone());
    let mut pending_rows = pending_xterm_rows(vault, snapshot, &xterm_rows)?;
    let report_row_written = match vault.read_cf_at(snapshot, ColumnFamily::Graph, &report_key)? {
        Some(existing) if existing == report_value => false,
        Some(existing) if existing != report_value => {
            pending_rows.push((
                ColumnFamily::Graph,
                report_key.clone(),
                report_value.clone(),
            ));
            true
        }
        Some(_) => unreachable!("report row equality is already exhausted"),
        None => {
            pending_rows.push((
                ColumnFamily::Graph,
                report_key.clone(),
                report_value.clone(),
            ));
            true
        }
    };

    let xterm_rows_written = pending_rows
        .iter()
        .filter(|(cf, _, _)| *cf == ColumnFamily::XTerm)
        .count();
    let committed_seq = if pending_rows.is_empty() {
        snapshot
    } else {
        let payload = ledger_payload(
            &report,
            xterm_rows_written,
            report_row_written,
            &report_key,
            &report_value,
        )?;
        let seq = vault.write_cf_batch_with_ledger_entry(
            pending_rows.clone(),
            EntryKind::Measure,
            SubjectId::Query(report_subject(&domain, panel.version)),
            payload,
            ActorId::Service(LEDGER_ACTOR.to_string()),
        )?;
        vault.flush()?;
        seq
    };

    verify_source_of_truth(
        vault,
        committed_seq,
        &xterm_rows,
        &report_key,
        &report_value,
        &report,
    )?;

    Ok(StructuredDomainLoomCommit {
        domain,
        committed_seq,
        rows_written: pending_rows.len(),
        xterm_rows_written,
        report_row_written,
        verified_xterm_rows: xterm_rows.len(),
        report_key,
        report_value_blake3: hash_hex(&report_value),
        sample_xterm_key,
        report,
    })
}

fn build_report(
    domain: &str,
    panel_version: u32,
    snapshot: Seq,
    cx_ids: &[CxId],
    plan: &MaterializationPlan,
    store: &LoomStore,
    config: StructuredDomainLoomConfig,
    slot_shapes: BTreeMap<String, SlotSketchInputShape>,
) -> StructuredDomainLoomReport {
    let n_lenses = slot_shapes.len();
    let n_constellations = cx_ids.len();
    let c_n2 = cross_term_upper_bound(n_lenses);
    let logical_pair_xterms = c_n2.saturating_mul(n_constellations);
    let physical_xterm_rows = store.xterm_count();
    let dda_signals_per_constellation = n_lenses.saturating_add(c_n2).saturating_add(1);
    let mut xterm_kind_counts = BTreeMap::new();
    for row in store.xterm_rows() {
        *xterm_kind_counts
            .entry(cross_term_kind_name(row.key.kind).to_string())
            .or_insert(0) += 1;
    }
    let abundance = AbundanceReport::new(
        n_lenses,
        n_constellations,
        logical_pair_xterms,
        NeffEstimate::Provisional {
            value: n_lenses as f32,
        },
        CeilingEstimate::Provisional {
            bits: (dda_signals_per_constellation.max(1) as f32).log2(),
        },
        store.measured_count(),
        physical_xterm_rows,
    );
    StructuredDomainLoomReport {
        domain: domain.to_string(),
        panel_version,
        source_snapshot: snapshot,
        source_cx_ids: cx_ids.to_vec(),
        n_lenses,
        n_constellations,
        c_n2_upper_bound: c_n2,
        dda_signals_per_constellation,
        dda_signals_total: dda_signal_yield(n_constellations, n_lenses),
        slot_sketch_dim: config.slot_sketch_dim,
        cross_term_kind_count: 4,
        plan_entries_per_constellation: plan.entries.len(),
        eager_plan_entries_per_constellation: plan.materialized_count(),
        completed_plan_entries_per_constellation: plan.entries.len(),
        logical_pair_xterms,
        physical_xterm_rows,
        measured_count: store.measured_count(),
        xterm_kind_counts,
        slot_shapes,
        abundance,
    }
}

fn pending_xterm_rows<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    rows: &[(Vec<u8>, Vec<u8>)],
) -> Result<Vec<(ColumnFamily, Vec<u8>, Vec<u8>)>>
where
    C: Clock,
{
    let mut pending = Vec::new();
    for (key, value) in rows {
        match vault.read_cf_at(snapshot, ColumnFamily::XTerm, key)? {
            Some(existing) if existing == *value => {}
            Some(_) => {
                return Err(loom_error(
                    CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH,
                    format!(
                        "existing xterm row {} differs from computed row",
                        hash_hex(key)
                    ),
                ));
            }
            None => pending.push((ColumnFamily::XTerm, key.clone(), value.clone())),
        }
    }
    Ok(pending)
}

fn verify_source_of_truth<C>(
    vault: &AsterVault<C>,
    seq: Seq,
    xterm_rows: &[(Vec<u8>, Vec<u8>)],
    report_key: &[u8],
    report_value: &[u8],
    report: &StructuredDomainLoomReport,
) -> Result<()>
where
    C: Clock,
{
    for (key, expected) in xterm_rows {
        let actual = vault
            .read_cf_at(seq, ColumnFamily::XTerm, key)?
            .ok_or_else(|| {
                loom_error(
                    CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH,
                    format!("missing committed xterm row {}", hash_hex(key)),
                )
            })?;
        if actual != *expected {
            return Err(loom_error(
                CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH,
                format!("xterm row {} failed readback", hash_hex(key)),
            ));
        }
    }
    let actual_report = vault
        .read_cf_at(seq, ColumnFamily::Graph, report_key)?
        .ok_or_else(|| {
            loom_error(
                CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH,
                "missing committed structured Loom report",
            )
        })?;
    if actual_report != report_value {
        return Err(loom_error(
            CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH,
            "structured Loom report bytes failed readback",
        ));
    }
    let decoded = decode_structured_domain_loom_report(&actual_report)?;
    if decoded != *report {
        return Err(loom_error(
            CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH,
            "structured Loom report decoded state differs from committed report",
        ));
    }
    Ok(())
}

fn ledger_payload(
    report: &StructuredDomainLoomReport,
    xterm_rows_written: usize,
    report_row_written: bool,
    report_key: &[u8],
    report_value: &[u8],
) -> Result<Vec<u8>> {
    let payload = serde_json::to_vec(&json!({
        "mode": "structured domain loom",
        "domain_hash": hash_hex(report.domain.as_bytes()),
        "panel_version": report.panel_version,
        "source_snapshot": report.source_snapshot,
        "input_hash": source_ids_hash(&report.source_cx_ids),
        "output_cfs": ["xterm", "graph"],
        "logical_pair_xterms": report.logical_pair_xterms,
        "physical_xterm_rows": report.physical_xterm_rows,
        "xterm_rows_written": xterm_rows_written,
        "report_row_written": report_row_written,
        "report_key_hash": hash_hex(report_key),
        "report_hash": hash_hex(report_value),
        "dda_signals_per_constellation": report.dda_signals_per_constellation,
        "dda_signals_total": report.dda_signals_total,
    }))
    .map_err(|error| CalyxError::aster_corrupt_shard(format!("encode Loom ledger: {error}")))?;
    RedactionPolicy::check_payload(&payload)?;
    Ok(payload)
}

fn active_panel_slots(panel: &Panel) -> Result<Vec<(SlotId, String)>> {
    if panel.version == 0 {
        return Err(loom_error(
            CALYX_LOOM_DOMAIN_INVALID,
            "structured Loom panel version must be greater than zero",
        ));
    }
    let slots = panel
        .slots
        .iter()
        .filter(|slot| slot.state == SlotState::Active)
        .map(|slot| (slot.slot_id, slot.slot_key.key().to_string()))
        .collect::<Vec<_>>();
    if slots.len() < 2 {
        return Err(loom_error(
            CALYX_LOOM_DOMAIN_INVALID,
            format!(
                "structured Loom requires at least two active slots, found {}",
                slots.len()
            ),
        ));
    }
    Ok(slots)
}

fn structured_plan(
    active_slots: &[(SlotId, String)],
    config: StructuredDomainLoomConfig,
) -> Result<MaterializationPlan> {
    if !config.pair_gain_bits.is_finite() {
        return Err(loom_error(
            CALYX_LOOM_DOMAIN_INVALID,
            "structured Loom pair_gain_bits must be finite",
        ));
    }
    let ids = active_slots
        .iter()
        .map(|(slot, _)| *slot)
        .collect::<Vec<_>>();
    plan_cross_terms_checked(&ids, |_a, _b| Ok(config.pair_gain_bits))
}

fn validate_config(config: StructuredDomainLoomConfig) -> Result<()> {
    if config.cache_capacity == 0 {
        return Err(loom_error(
            CALYX_LOOM_DOMAIN_INVALID,
            "structured Loom cache_capacity must be greater than zero",
        ));
    }
    if config.slot_sketch_dim < 4 {
        return Err(loom_error(
            CALYX_LOOM_DOMAIN_INVALID,
            "structured Loom slot_sketch_dim must be at least 4",
        ));
    }
    Ok(())
}

fn ensure_unique_cx_ids(cx_ids: &[CxId]) -> Result<()> {
    if cx_ids.is_empty() {
        return Err(loom_error(
            CALYX_LOOM_DOMAIN_INVALID,
            "structured Loom domain requires at least one cx id",
        ));
    }
    let mut seen = BTreeSet::new();
    for cx_id in cx_ids {
        if !seen.insert(*cx_id) {
            return Err(loom_error(
                CALYX_LOOM_DOMAIN_INVALID,
                format!("duplicate structured Loom cx id {cx_id}"),
            ));
        }
    }
    Ok(())
}

fn encode_report(report: &StructuredDomainLoomReport) -> Result<Vec<u8>> {
    serde_json::to_vec(report)
        .map_err(|error| CalyxError::aster_corrupt_shard(format!("encode Loom report: {error}")))
}

fn report_subject(domain: &str, panel_version: u32) -> Vec<u8> {
    blake3::hash(format!("structured-domain-loom:{domain}:{panel_version}").as_bytes())
        .as_bytes()
        .to_vec()
}

fn source_ids_hash(ids: &[CxId]) -> String {
    let mut hasher = blake3::Hasher::new();
    for id in ids {
        hasher.update(id.as_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

fn cross_term_kind_name(kind: CrossTermKind) -> &'static str {
    match kind {
        CrossTermKind::Agreement => "agreement",
        CrossTermKind::Delta => "delta",
        CrossTermKind::Interaction => "interaction",
        CrossTermKind::Concat => "concat",
    }
}

fn hash_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}
