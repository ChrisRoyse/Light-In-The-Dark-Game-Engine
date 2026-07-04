use std::collections::BTreeMap;

use calyx_aster::cf::ColumnFamily;
use calyx_core::{AnchorKind, CalyxError, Constellation, CxId, Modality, Panel, VaultStore};
use serde::Serialize;

use super::core::{
    active_slots, anchor_label, dense, has_anchor_kind, load_context, load_docs, parse_anchor,
    write_json_row,
};
use super::model::{
    KernelFirstAssociateOut, KernelFirstComposedOut, KernelFirstDecomposeOut,
    KernelFirstDeriveKernelOut, KernelFirstDifferentiateOut, KernelFirstGrowthOut, KernelFirstOut,
    KernelFirstStagesOut, KernelFirstWriteReadbackOut, bits_report_key, hex, kernel_first_key,
    kernel_key,
};
use super::parse::KernelFirstArgs;
use super::{abundance, bits, kernel, propose};
use crate::error::{CliError, CliResult};
use crate::output::print_json;

const SCHEMA: &str = "calyx.kernel_first.orchestrator.v1";
const SOURCE_OF_TRUTH: &str = "Aster Base constellations + XTerm/TemporalXTerm associations + AnnealReport bits rows + Kernel rows + AnnealOperators proposal rows";
const MIN_ACTIVE_LENSES: usize = 10;
const TEMPORAL_SCHEMA: &str = "calyx.kernel_first.temporal_lead_lag.v1";

pub(super) fn command(args: KernelFirstArgs) -> CliResult {
    let ctx = load_context(&args.vault)?;
    let docs = load_docs(&ctx.vault)?;
    let anchor = parse_anchor(&args.anchor)?;
    let label = anchor_label(&anchor);
    let run_key = kernel_first_key(&label);
    let mut report = calculate(&ctx.state.panel, &docs, &anchor, &label, &run_key)?;
    let xterm_rows = write_and_verify_xterm_rows(&ctx.vault, &ctx.state.panel, &docs)?;
    if xterm_rows as u64 != report.stages.associate.xterm_rows {
        return Err(kernel_first_error(
            "CALYX_KERNEL_FIRST_XTERM_COUNT_MISMATCH",
            "kernel-first XTerm row count differed from the calculated association count",
            "inspect sparse slot materialization before trusting this run",
        ));
    }
    let temporal_rows = write_and_verify_temporal_rows(&ctx.vault, &docs)?;
    if temporal_rows as u64 != report.stages.associate.temporal_xterm_rows {
        return Err(kernel_first_error(
            "CALYX_KERNEL_FIRST_TEMPORAL_COUNT_MISMATCH",
            "kernel-first TemporalXTerm row count differed from the calculated lead/lag count",
            "inspect temporal ordering before trusting this run",
        ));
    }

    write_and_verify_json_row(
        &ctx.vault,
        ColumnFamily::AnnealReport,
        bits_report_key(&label),
        &report.bits,
    )?;
    write_and_verify_json_row(
        &ctx.vault,
        ColumnFamily::Kernel,
        kernel_key(Some(&label)),
        &report.kernel,
    )?;
    write_and_verify_json_row(
        &ctx.vault,
        ColumnFamily::AnnealOperators,
        propose::proposal_key(&label),
        &report.growth.proposal,
    )?;
    let raw =
        write_and_verify_json_row(&ctx.vault, ColumnFamily::Kernel, run_key.clone(), &report)?;
    report.write_readback = Some(KernelFirstWriteReadbackOut {
        cf: "kernel".to_string(),
        key_hex: hex(&run_key),
        bytes: raw.len(),
        blake3: blake3::hash(&raw).to_hex().to_string(),
    });
    print_json(&report)
}

pub(super) fn calculate(
    panel: &Panel,
    docs: &std::collections::BTreeMap<CxId, Constellation>,
    anchor: &AnchorKind,
    label: &str,
    run_key: &[u8],
) -> CliResult<KernelFirstOut> {
    if docs.is_empty() {
        return Err(kernel_first_error(
            "CALYX_KERNEL_FIRST_EMPTY_CORPUS",
            "kernel-first requires at least one persisted constellation",
            "ingest grounded structured records into the Aster vault first",
        ));
    }
    let active = active_slots(panel);
    if active.len() < MIN_ACTIVE_LENSES {
        return Err(kernel_first_error(
            "CALYX_KERNEL_FIRST_INSUFFICIENT_LENSES",
            "kernel-first requires at least ten active lenses",
            "add or unpark a diverse >=10 lens panel before orchestration",
        ));
    }

    let anchored_records = docs
        .values()
        .filter(|cx| has_anchor_kind(cx, anchor))
        .count();
    let abundance = abundance::calculate(
        docs,
        &active.iter().map(|slot| slot.slot_id).collect::<Vec<_>>(),
    );
    let bits_key = bits_report_key(label);
    let bits = bits::calculate(panel, docs, anchor, label, true, &bits_key)?;
    let kernel = kernel::calculate(docs, Some(anchor))?;
    let proposal = propose::calculate(panel, docs, anchor, label)?;
    let low_signal_slots = bits.per_slot.iter().filter(|slot| slot.low_signal).count();
    let total_slot_bits = bits.per_slot.iter().map(|slot| slot.bits).sum::<f64>();
    let within_record_slot_pairs = docs
        .values()
        .map(|cx| {
            let materialized = active
                .iter()
                .filter(|slot| dense(cx, slot.slot_id).is_some())
                .count();
            pairs(materialized)
        })
        .sum::<u64>();
    let grounding_ok = kernel.grounding_gaps.is_empty() && kernel.recall >= 1.0;
    let sufficiency_ok = bits.panel_sufficiency >= 1.0;
    let deficit = (1.0 - bits.panel_sufficiency).max(0.0);

    Ok(KernelFirstOut {
        schema: SCHEMA.to_string(),
        issue: 1424,
        anchor: label.to_string(),
        source_of_truth: SOURCE_OF_TRUTH.to_string(),
        run_key_hex: hex(run_key),
        stages: KernelFirstStagesOut {
            decompose: KernelFirstDecomposeOut {
                total_records: docs.len(),
                active_lenses: active.len(),
                anchored_records,
                explicit_slots: active
                    .iter()
                    .filter(|slot| slot.modality == Modality::Structured)
                    .count(),
                latent_slots: active
                    .iter()
                    .filter(|slot| slot.modality != Modality::Structured)
                    .count(),
            },
            associate: KernelFirstAssociateOut {
                within_record_slot_pairs,
                between_record_pairs: pairs(docs.len()),
                temporal_lead_lag_pairs: docs.len().saturating_sub(1) as u64,
                materialized_slots: abundance.materialized,
                xterm_rows: within_record_slot_pairs,
                temporal_xterm_rows: docs.len().saturating_sub(1) as u64,
            },
            differentiate: KernelFirstDifferentiateOut {
                panel_sufficiency: bits.panel_sufficiency,
                n_eff: abundance.n_eff,
                low_signal_slots,
                total_slot_bits,
            },
            derive_kernel: KernelFirstDeriveKernelOut {
                kernel_size: kernel.kernel_size,
                recall: kernel.recall,
                grounding_gap_count: kernel.grounding_gaps.len(),
            },
        },
        abundance,
        bits,
        kernel,
        composed_capabilities: KernelFirstComposedOut {
            kernel_index: ready_or_blocked(grounding_ok, "kernel row readback is grounded"),
            kernel_answer: ready_or_blocked(grounding_ok, "answers must read from grounded kernel"),
            guard: ready_or_blocked(total_slot_bits > 0.0, "guard requires differentiated bits"),
            predict: ready_or_blocked(sufficiency_ok, "prediction requires panel sufficiency"),
            impute: ready_or_blocked(sufficiency_ok, "imputation requires panel sufficiency"),
            forecast: ready_or_blocked(sufficiency_ok, "forecast requires panel sufficiency"),
            search: ready_or_blocked(grounding_ok, "search is kernel-scoped"),
        },
        growth: KernelFirstGrowthOut {
            proposal_required: deficit > 0.0,
            deficit,
            proposal,
        },
        write_readback: None,
    })
}

pub(super) fn write_and_verify_xterm_rows(
    vault: &calyx_aster::vault::AsterVault,
    panel: &Panel,
    docs: &BTreeMap<CxId, Constellation>,
) -> CliResult<usize> {
    let active = active_slots(panel);
    let mut store = calyx_loom::LoomStore::new(docs.len().saturating_mul(active.len()).max(1));
    for cx in docs.values() {
        let mut slots = BTreeMap::new();
        for slot in &active {
            if let Some(values) = dense(cx, slot.slot_id) {
                slots.insert(slot.slot_id, values.to_vec());
            }
        }
        if slots.len() >= 2 {
            store.weave(cx.cx_id, &slots)?;
        }
    }
    let rows = store.xterm_kv_rows()?;
    for (key, value) in &rows {
        vault.write_cf(ColumnFamily::XTerm, key.clone(), value.clone())?;
    }
    vault.flush()?;
    for (key, value) in &rows {
        let readback = vault
            .read_cf_at(vault.snapshot(), ColumnFamily::XTerm, key)?
            .ok_or_else(|| {
                kernel_first_error(
                    "CALYX_KERNEL_FIRST_XTERM_ROW_MISSING",
                    "kernel-first XTerm row was missing immediately after write",
                    "inspect the Aster XTerm CF and rerun the orchestrator",
                )
            })?;
        if readback != *value {
            return Err(kernel_first_error(
                "CALYX_KERNEL_FIRST_XTERM_READBACK_MISMATCH",
                "kernel-first XTerm row bytes differed immediately after write",
                "inspect Aster XTerm CF integrity before trusting this run",
            ));
        }
    }
    Ok(rows.len())
}

pub(super) fn write_and_verify_temporal_rows(
    vault: &calyx_aster::vault::AsterVault,
    docs: &BTreeMap<CxId, Constellation>,
) -> CliResult<usize> {
    let mut ordered = docs.values().collect::<Vec<_>>();
    ordered.sort_by_key(|cx| (cx.created_at, cx.cx_id));
    let mut rows = Vec::new();
    for pair in ordered.windows(2) {
        let from = pair[0];
        let to = pair[1];
        let row = TemporalLeadLagRow {
            schema: TEMPORAL_SCHEMA,
            from_cx_id: from.cx_id.to_string(),
            to_cx_id: to.cx_id.to_string(),
            from_created_at: from.created_at,
            to_created_at: to.created_at,
            lead_lag: to.created_at.saturating_sub(from.created_at),
        };
        let key = temporal_key(from.cx_id, to.cx_id);
        let bytes = serde_json::to_vec(&row).map_err(|error| {
            CliError::usage(format!("serialize temporal lead/lag row: {error}"))
        })?;
        rows.push((key, bytes));
    }
    for (key, value) in &rows {
        vault.write_cf(ColumnFamily::TemporalXTerm, key.clone(), value.clone())?;
    }
    vault.flush()?;
    for (key, value) in &rows {
        let readback = vault
            .read_cf_at(vault.snapshot(), ColumnFamily::TemporalXTerm, key)?
            .ok_or_else(|| {
                kernel_first_error(
                    "CALYX_KERNEL_FIRST_TEMPORAL_ROW_MISSING",
                    "kernel-first TemporalXTerm row was missing immediately after write",
                    "inspect the Aster TemporalXTerm CF and rerun the orchestrator",
                )
            })?;
        if readback != *value {
            return Err(kernel_first_error(
                "CALYX_KERNEL_FIRST_TEMPORAL_READBACK_MISMATCH",
                "kernel-first TemporalXTerm row bytes differed immediately after write",
                "inspect Aster TemporalXTerm CF integrity before trusting this run",
            ));
        }
    }
    Ok(rows.len())
}

fn write_and_verify_json_row<T: serde::Serialize>(
    vault: &calyx_aster::vault::AsterVault,
    cf: ColumnFamily,
    key: Vec<u8>,
    value: &T,
) -> CliResult<Vec<u8>> {
    let bytes = write_json_row(vault, cf, key.clone(), value)?;
    let readback = vault
        .read_cf_at(vault.snapshot(), cf, &key)?
        .ok_or_else(|| {
            kernel_first_error(
                "CALYX_KERNEL_FIRST_ROW_MISSING",
                "kernel-first row was missing immediately after write",
                "inspect the Aster vault and rerun the orchestrator",
            )
        })?;
    if readback != bytes {
        return Err(kernel_first_error(
            "CALYX_KERNEL_FIRST_READBACK_MISMATCH",
            "kernel-first row bytes differed immediately after write",
            "inspect Aster CF integrity before trusting this run",
        ));
    }
    Ok(readback)
}

#[derive(Serialize)]
struct TemporalLeadLagRow {
    schema: &'static str,
    from_cx_id: String,
    to_cx_id: String,
    from_created_at: u64,
    to_created_at: u64,
    lead_lag: u64,
}

fn temporal_key(from: CxId, to: CxId) -> Vec<u8> {
    let mut out = Vec::with_capacity(33);
    out.extend_from_slice(from.as_bytes());
    out.extend_from_slice(to.as_bytes());
    out.push(1);
    out
}

fn pairs(n: usize) -> u64 {
    let n = n as u64;
    n.saturating_mul(n.saturating_sub(1)) / 2
}

fn ready_or_blocked(ready: bool, detail: &str) -> String {
    if ready {
        format!("ready:{detail}")
    } else {
        format!("blocked:{detail}")
    }
}

fn kernel_first_error(code: &'static str, message: &str, remediation: &'static str) -> CliError {
    CliError::from(CalyxError {
        code,
        message: message.to_string(),
        remediation,
    })
}
