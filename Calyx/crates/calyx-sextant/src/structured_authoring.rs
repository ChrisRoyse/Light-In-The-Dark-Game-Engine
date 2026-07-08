//! Durable semantic authoring operations over structured constellations.

use std::collections::{BTreeMap, BTreeSet};

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::{AsterVault, encode};
use calyx_core::{Clock, Constellation, CxId, Result, Seq, SlotId, SlotVector, VaultStore};

use crate::error::{
    CALYX_SEXTANT_CX_MISSING, CALYX_SEXTANT_INDEX_EMPTY, CALYX_SEXTANT_QUERY_SHAPE,
    CALYX_SEXTANT_VECTOR_SHAPE, sextant_error,
};
use crate::hit::Hit;
use crate::index::HnswIndex;
use crate::navigation::{ConsensusHit, ConsensusReport};
use crate::slot_index_map::SlotIndexMap;
use crate::structured_authoring_store::{
    hex_bytes, persist_structured_authoring_row, row_preimage_digest, structured_authoring_key,
};
use crate::structured_authoring_types::{
    STRUCTURED_AUTHORING_SCHEMA, StructuredAuthoringArtifact, StructuredAuthoringDefinition,
    StructuredAuthoringDefinitionSlot, StructuredAuthoringHit, StructuredAuthoringOperation,
    StructuredAuthoringRequest, StructuredAuthoringRow, StructuredAuthoringRun,
    StructuredAuthoringSlotEvidence, StructuredAuthoringStatus,
};
use crate::{SearchEngine, agree, define, disagree, neighbors};

struct AuthoringContext {
    engine: SearchEngine,
    docs: BTreeMap<CxId, Constellation>,
    source_base_rows: usize,
    indexed_constellations: usize,
    per_slot_indexed_counts: BTreeMap<SlotId, usize>,
}

pub fn materialize_structured_authoring_op<C>(
    vault: &AsterVault<C>,
    request: StructuredAuthoringRequest,
) -> Result<StructuredAuthoringRun>
where
    C: Clock,
{
    validate_request(&request)?;
    let source_snapshot = request.snapshot.unwrap_or_else(|| vault.snapshot());
    let subject = get_subject(vault, request.subject_cx_id, source_snapshot)?;
    let selected_slots = selected_slots(&request, &subject)?;
    let context = build_context(vault, source_snapshot, &selected_slots, request.seed)?;
    let key = structured_authoring_key(&request.action_id);
    let mut row = base_row(&request, source_snapshot, selected_slots, &key, &context);
    apply_operation(&context, &request, &mut row)?;
    row.lowered_artifact.row_preimage_blake3 = row_preimage_digest(&row)?;
    persist_structured_authoring_row(vault, key, row, source_snapshot)
}

fn validate_request(request: &StructuredAuthoringRequest) -> Result<()> {
    if request.action_id.trim().is_empty() {
        return Err(sextant_error(
            CALYX_SEXTANT_QUERY_SHAPE,
            "structured authoring action_id must not be empty",
        ));
    }
    if request.k == 0 {
        return Err(sextant_error(
            CALYX_SEXTANT_QUERY_SHAPE,
            "structured authoring k must be greater than zero",
        ));
    }
    validate_slot_set(&request.slot_filter)?;
    match request.operation {
        StructuredAuthoringOperation::Neighbors | StructuredAuthoringOperation::Define => {
            if request.lens.is_none() || !request.slot_filter.is_empty() {
                return Err(sextant_error(
                    CALYX_SEXTANT_QUERY_SHAPE,
                    "define/neighbors require exactly one lens and no slot filter",
                ));
            }
        }
        StructuredAuthoringOperation::Agree | StructuredAuthoringOperation::Disagree => {
            if request.lens.is_some() || request.slot_filter.len() == 1 {
                return Err(sextant_error(
                    CALYX_SEXTANT_QUERY_SHAPE,
                    "agree/disagree use zero or at least two slot-filter lenses and no single lens",
                ));
            }
        }
    }
    Ok(())
}

fn validate_slot_set(slots: &[SlotId]) -> Result<()> {
    let mut seen = BTreeSet::new();
    for slot in slots {
        if !seen.insert(*slot) {
            return Err(sextant_error(
                CALYX_SEXTANT_QUERY_SHAPE,
                format!("duplicate structured authoring slot {slot}"),
            ));
        }
    }
    Ok(())
}

fn get_subject<C>(vault: &AsterVault<C>, cx_id: CxId, snapshot: Seq) -> Result<Constellation>
where
    C: Clock,
{
    vault.get(cx_id, snapshot).map_err(|error| {
        if error.code == "CALYX_STALE_DERIVED" {
            sextant_error(
                CALYX_SEXTANT_CX_MISSING,
                format!("subject constellation {cx_id} is missing"),
            )
        } else {
            error
        }
    })
}

fn selected_slots(
    request: &StructuredAuthoringRequest,
    subject: &Constellation,
) -> Result<Vec<SlotId>> {
    match request.operation {
        StructuredAuthoringOperation::Neighbors => {
            let lens = request.lens.expect("validated lens");
            require_dense_slot(subject, lens)?;
            Ok(vec![lens])
        }
        StructuredAuthoringOperation::Define => {
            let lens = request.lens.expect("validated lens");
            require_dense_slot(subject, lens)?;
            let slots = dense_subject_slots(subject);
            if slots.is_empty() {
                return Err(sextant_error(
                    CALYX_SEXTANT_VECTOR_SHAPE,
                    format!("subject {} has no dense authoring slots", subject.cx_id),
                ));
            }
            Ok(slots)
        }
        StructuredAuthoringOperation::Agree | StructuredAuthoringOperation::Disagree => {
            let slots = if request.slot_filter.is_empty() {
                dense_subject_slots(subject)
            } else {
                for slot in &request.slot_filter {
                    require_dense_slot(subject, *slot)?;
                }
                request.slot_filter.clone()
            };
            if slots.len() < 2 {
                return Err(sextant_error(
                    crate::CALYX_SEXTANT_CONSENSUS_INSUFFICIENT_LENSES,
                    format!(
                        "subject {} exposes {} dense lens(es); cross-lens consensus needs 2",
                        subject.cx_id,
                        slots.len()
                    ),
                ));
            }
            Ok(slots)
        }
    }
}

fn require_dense_slot(subject: &Constellation, slot: SlotId) -> Result<()> {
    match subject.slots.get(&slot) {
        Some(SlotVector::Dense { .. }) => Ok(()),
        Some(_) => Err(sextant_error(
            CALYX_SEXTANT_VECTOR_SHAPE,
            format!(
                "subject {} slot {slot} is not a dense vector",
                subject.cx_id
            ),
        )),
        None => Err(sextant_error(
            CALYX_SEXTANT_VECTOR_SHAPE,
            format!("subject {} lacks slot {slot}", subject.cx_id),
        )),
    }
}

fn dense_subject_slots(subject: &Constellation) -> Vec<SlotId> {
    subject
        .slots
        .iter()
        .filter_map(|(slot, vector)| matches!(vector, SlotVector::Dense { .. }).then_some(*slot))
        .collect()
}

fn build_context<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    selected_slots: &[SlotId],
    seed: u64,
) -> Result<AuthoringContext>
where
    C: Clock,
{
    let base_rows = vault.scan_cf_at(snapshot, ColumnFamily::Base)?;
    let mut dims = BTreeMap::new();
    for (_, base_bytes) in &base_rows {
        let base = encode::decode_constellation_base(base_bytes)?;
        let cx = vault.get(base.cx_id, snapshot)?;
        for slot in selected_slots {
            if let Some(SlotVector::Dense { dim, .. }) = cx.slots.get(slot) {
                match dims.insert(*slot, *dim) {
                    Some(existing) if existing != *dim => {
                        return Err(sextant_error(
                            CALYX_SEXTANT_VECTOR_SHAPE,
                            format!("slot {slot} has mixed dense dimensions {existing} and {dim}"),
                        ));
                    }
                    _ => {}
                }
            }
        }
    }
    let indexes = SlotIndexMap::new();
    for slot in selected_slots {
        let dim = dims.get(slot).copied().ok_or_else(|| {
            sextant_error(
                CALYX_SEXTANT_INDEX_EMPTY,
                format!("slot {slot} has no dense vectors at snapshot {snapshot}"),
            )
        })?;
        indexes.register(HnswIndex::new(*slot, dim, seed ^ u64::from(slot.get())))?;
    }

    let mut docs = BTreeMap::new();
    let mut indexed_counts = selected_slots
        .iter()
        .map(|slot| (*slot, 0_usize))
        .collect::<BTreeMap<_, _>>();
    let mut indexed_constellations = BTreeSet::new();
    for (_, base_bytes) in &base_rows {
        let base = encode::decode_constellation_base(base_bytes)?;
        let cx = vault.get(base.cx_id, snapshot)?;
        let mut inserted_any = false;
        for slot in selected_slots {
            let Some(SlotVector::Dense { dim, .. }) = cx.slots.get(slot) else {
                continue;
            };
            let expected_dim = dims[slot];
            if *dim != expected_dim {
                return Err(sextant_error(
                    CALYX_SEXTANT_VECTOR_SHAPE,
                    format!("slot {slot} dense dim {dim} differs from expected {expected_dim}"),
                ));
            }
            indexes.insert(*slot, cx.cx_id, cx.slots[slot].clone(), snapshot)?;
            *indexed_counts.entry(*slot).or_default() += 1;
            inserted_any = true;
        }
        if inserted_any {
            indexed_constellations.insert(cx.cx_id);
        }
        docs.insert(cx.cx_id, cx);
    }
    for slot in selected_slots {
        indexes.set_base_seq(*slot, snapshot)?;
    }
    let mut engine = SearchEngine::new(indexes);
    for cx in docs.values() {
        engine.put_constellation(cx.clone());
    }
    Ok(AuthoringContext {
        engine,
        docs,
        source_base_rows: base_rows.len(),
        indexed_constellations: indexed_constellations.len(),
        per_slot_indexed_counts: indexed_counts,
    })
}

fn base_row(
    request: &StructuredAuthoringRequest,
    source_snapshot: Seq,
    selected_slots: Vec<SlotId>,
    key: &[u8],
    context: &AuthoringContext,
) -> StructuredAuthoringRow {
    StructuredAuthoringRow {
        schema: STRUCTURED_AUTHORING_SCHEMA.to_string(),
        action_id: request.action_id.clone(),
        operation: request.operation,
        subject_cx_id: request.subject_cx_id,
        source_snapshot_seq: source_snapshot,
        lens: request.lens,
        slot_filter: request.slot_filter.clone(),
        selected_slots,
        k: request.k,
        status: StructuredAuthoringStatus::Returned,
        code: "CALYX-STRUCTURED-AUTHORING-RETURNED".to_string(),
        reasons: Vec::new(),
        hits: Vec::new(),
        definition: None,
        skipped_insufficient_overlap: Vec::new(),
        lowered_artifact: StructuredAuthoringArtifact {
            key_hex: hex_bytes(key),
            row_preimage_blake3: String::new(),
            source_base_rows: context.source_base_rows,
            indexed_constellations: context.indexed_constellations,
            per_slot_indexed_counts: context.per_slot_indexed_counts.clone(),
        },
    }
}

fn apply_operation(
    context: &AuthoringContext,
    request: &StructuredAuthoringRequest,
    row: &mut StructuredAuthoringRow,
) -> Result<()> {
    match request.operation {
        StructuredAuthoringOperation::Neighbors => {
            let lens = request.lens.expect("validated lens");
            let hits = neighbors(
                &context.engine,
                request.subject_cx_id,
                lens,
                request.k.saturating_add(1),
            )?;
            row.hits = hits
                .into_iter()
                .filter(|hit| hit.cx_id != request.subject_cx_id)
                .take(request.k)
                .map(|hit| search_hit_to_row(context, hit, Some(lens)))
                .collect::<Result<Vec<_>>>()?;
            renumber_authoring_hits(&mut row.hits);
            mark_no_neighbors(
                row,
                "neighbors returned no related structured constellations",
            );
        }
        StructuredAuthoringOperation::Define => {
            let lens = request.lens.expect("validated lens");
            let definition = define(&context.engine, request.subject_cx_id, lens, request.k)?;
            row.definition = Some(definition_to_row(request.subject_cx_id, definition)?);
        }
        StructuredAuthoringOperation::Agree => {
            let consensus = agree(
                &context.engine,
                request.subject_cx_id,
                request.k,
                Some(&row.selected_slots),
            )?;
            apply_consensus(context, row, consensus)?;
            mark_no_neighbors(row, "agree returned no structured consensus matches");
        }
        StructuredAuthoringOperation::Disagree => {
            let consensus = disagree(
                &context.engine,
                request.subject_cx_id,
                request.k,
                Some(&row.selected_slots),
            )?;
            apply_consensus(context, row, consensus)?;
            mark_no_neighbors(row, "disagree returned no structured contradiction matches");
        }
    }
    Ok(())
}

fn apply_consensus(
    context: &AuthoringContext,
    row: &mut StructuredAuthoringRow,
    consensus: ConsensusReport,
) -> Result<()> {
    row.hits = consensus
        .hits
        .into_iter()
        .map(|hit| consensus_hit_to_row(context, hit))
        .collect::<Result<Vec<_>>>()?;
    row.skipped_insufficient_overlap = consensus.skipped_insufficient_overlap;
    Ok(())
}

fn search_hit_to_row(
    context: &AuthoringContext,
    hit: Hit,
    fallback_slot: Option<SlotId>,
) -> Result<StructuredAuthoringHit> {
    let cx = doc(context, hit.cx_id)?;
    let mut per_slot = hit
        .per_lens
        .into_iter()
        .map(|entry| StructuredAuthoringSlotEvidence {
            slot: entry.slot,
            score: entry.raw_score,
        })
        .collect::<Vec<_>>();
    if per_slot.is_empty() {
        if let Some(slot) = fallback_slot {
            per_slot.push(StructuredAuthoringSlotEvidence {
                slot,
                score: hit.score,
            });
        }
    }
    Ok(StructuredAuthoringHit {
        cx_id: hit.cx_id,
        rank: hit.rank,
        score: hit.score,
        mean_cosine: None,
        min_cosine: None,
        max_cosine: None,
        spread: None,
        per_slot,
        provenance_seq: cx.provenance.seq,
        provenance_hash_hex: hex_bytes(&cx.provenance.hash),
        metadata: cx.metadata.clone(),
    })
}

fn consensus_hit_to_row(
    context: &AuthoringContext,
    hit: ConsensusHit,
) -> Result<StructuredAuthoringHit> {
    let cx = doc(context, hit.cx_id)?;
    Ok(StructuredAuthoringHit {
        cx_id: hit.cx_id,
        rank: hit.rank,
        score: hit.score,
        mean_cosine: Some(hit.mean_cosine),
        min_cosine: Some(hit.min_cosine),
        max_cosine: Some(hit.max_cosine),
        spread: Some(hit.spread),
        per_slot: hit
            .per_slot
            .into_iter()
            .map(|entry| StructuredAuthoringSlotEvidence {
                slot: entry.slot,
                score: entry.cosine,
            })
            .collect(),
        provenance_seq: cx.provenance.seq,
        provenance_hash_hex: hex_bytes(&cx.provenance.hash),
        metadata: cx.metadata.clone(),
    })
}

fn definition_to_row(
    subject_cx_id: CxId,
    definition: Constellation,
) -> Result<StructuredAuthoringDefinition> {
    let mut slots = Vec::new();
    for (slot, vector) in definition.slots {
        let SlotVector::Dense { dim, data } = vector else {
            continue;
        };
        slots.push(StructuredAuthoringDefinitionSlot {
            slot,
            dimension: dim as usize,
            centroid: data,
        });
    }
    slots.sort_by_key(|slot| slot.slot);
    if slots.is_empty() {
        return Err(sextant_error(
            CALYX_SEXTANT_INDEX_EMPTY,
            "structured define produced no dense definition slots",
        ));
    }
    Ok(StructuredAuthoringDefinition {
        subject_cx_id,
        slots,
    })
}

fn mark_no_neighbors(row: &mut StructuredAuthoringRow, reason: &'static str) {
    if row.hits.is_empty() {
        row.status = StructuredAuthoringStatus::NoNeighbors;
        row.code = "CALYX-STRUCTURED-AUTHORING-NO-NEIGHBORS".to_string();
        row.reasons.push(reason.to_string());
    }
}

fn renumber_authoring_hits(hits: &mut [StructuredAuthoringHit]) {
    for (idx, hit) in hits.iter_mut().enumerate() {
        hit.rank = idx + 1;
    }
}

fn doc(context: &AuthoringContext, cx_id: CxId) -> Result<&Constellation> {
    context.docs.get(&cx_id).ok_or_else(|| {
        sextant_error(
            CALYX_SEXTANT_CX_MISSING,
            format!("authoring hit {cx_id} missing from loaded Aster docs"),
        )
    })
}
