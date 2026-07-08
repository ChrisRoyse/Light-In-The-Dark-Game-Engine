//! Durable structured-constellation search over per-slot indexes.

use std::collections::{BTreeMap, BTreeSet};

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::{AsterVault, encode};
use calyx_core::{
    Clock, Constellation, CxId, METADATA_TEMPORAL_LANE_STATE, Result, Seq, SlotId, SlotVector,
    TEMPORAL_LANE_INACTIVE, VaultStore,
};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::Serialize;

use crate::error::{
    CALYX_SEXTANT_CX_MISSING, CALYX_SEXTANT_INDEX_EMPTY, CALYX_SEXTANT_QUERY_SHAPE,
    CALYX_SEXTANT_STRUCTURED_SEARCH_READBACK, CALYX_SEXTANT_VECTOR_SHAPE, sextant_error,
};
use crate::fusion::{FusionContext, FusionStrategy, rrf_fuse};
use crate::hit::{FreshnessTag, Hit, ProvenanceSource};
use crate::index::{HnswIndex, MaxSimIndex};
use crate::slot_index_map::SlotIndexMap;
use crate::structured_search_types::{
    STRUCTURED_SEARCH_KEY_PREFIX, STRUCTURED_SEARCH_SCHEMA, StructuredSearchArtifact,
    StructuredSearchRequest, StructuredSearchRow, StructuredSearchRun,
};
use crate::util::{event_time_secs_from_ts, hex32};

const STRUCTURED_SEARCH_ACTOR: &str = "calyx-sextant-structured-search";

#[derive(Serialize)]
struct StructuredSearchLedgerPayload<'a> {
    schema: &'static str,
    event: &'static str,
    search_id: &'a str,
    query_cx_id: CxId,
    source_snapshot_seq: Seq,
    slots: &'a [SlotId],
    k: usize,
    hit_count: usize,
    row_digest: &'a str,
}

pub fn materialize_structured_search<C>(
    vault: &AsterVault<C>,
    request: StructuredSearchRequest,
) -> Result<StructuredSearchRun>
where
    C: Clock,
{
    validate_request(&request)?;
    let source_snapshot = request.snapshot.unwrap_or_else(|| vault.snapshot());
    let key = structured_search_key(&request.search_id);
    let query = vault
        .get(request.query_cx_id, source_snapshot)
        .map_err(|error| {
            if error.code == "CALYX_STALE_DERIVED" {
                sextant_error(
                    CALYX_SEXTANT_CX_MISSING,
                    format!("query constellation {} is missing", request.query_cx_id),
                )
            } else {
                error
            }
        })?;
    let query_vectors = query_vectors_for_slots(&query, &request.slots)?;
    let (indexes, docs, source_base_rows, indexed_counts, indexed_constellations) =
        build_indexes(vault, source_snapshot, &request, &query_vectors)?;
    let per_slot_hits = per_slot_search(&indexes, &query_vectors, &request)?;
    let context = FusionContext {
        k: request.k.saturating_add(usize::from(request.exclude_query)),
        explain: request.explain,
        strategy: FusionStrategy::Rrf,
        weights: BTreeMap::new(),
        stage1_slots: Vec::new(),
    };
    let mut hits = rrf_fuse(&per_slot_hits, &context);
    if request.exclude_query {
        hits.retain(|hit| hit.cx_id != request.query_cx_id);
    }
    hits.truncate(request.k);
    attach_stored_hit_state(&mut hits, &docs, source_snapshot)?;
    renumber_hits(&mut hits);
    if hits.is_empty() {
        return Err(sextant_error(
            CALYX_SEXTANT_INDEX_EMPTY,
            "structured search produced no non-query hits",
        ));
    }
    let mut row = StructuredSearchRow {
        schema: STRUCTURED_SEARCH_SCHEMA.to_string(),
        search_id: request.search_id.clone(),
        query_cx_id: request.query_cx_id,
        source_snapshot_seq: source_snapshot,
        slots: request.slots.clone(),
        k: request.k,
        ef: request.ef,
        exclude_query: request.exclude_query,
        fusion: FusionStrategy::Rrf,
        hits,
        lowered_artifact: StructuredSearchArtifact {
            key_hex: hex_bytes(&key),
            row_preimage_blake3: String::new(),
            source_base_rows,
            indexed_constellations,
            per_slot_indexed_counts: indexed_counts,
            per_slot_hit_counts: per_slot_hits
                .iter()
                .map(|(slot, hits)| (*slot, hits.len()))
                .collect(),
        },
    };
    let row_preimage_blake3 = row_preimage_digest(&row)?;
    row.lowered_artifact.row_preimage_blake3 = row_preimage_blake3;
    persist_row(vault, key, row, source_snapshot)
}

pub fn structured_search_key(search_id: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity(STRUCTURED_SEARCH_KEY_PREFIX.len() + 32);
    key.extend_from_slice(STRUCTURED_SEARCH_KEY_PREFIX);
    key.extend_from_slice(blake3::hash(search_id.as_bytes()).as_bytes());
    key
}

pub fn read_structured_search_at<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
) -> Result<Option<StructuredSearchRow>>
where
    C: Clock,
{
    vault
        .read_cf_at(snapshot, ColumnFamily::Graph, key)?
        .map(|bytes| decode_row(&bytes))
        .transpose()
}

fn validate_request(request: &StructuredSearchRequest) -> Result<()> {
    if request.search_id.trim().is_empty() {
        return Err(sextant_error(
            CALYX_SEXTANT_QUERY_SHAPE,
            "structured search_id must not be empty",
        ));
    }
    if request.k == 0 {
        return Err(sextant_error(
            CALYX_SEXTANT_QUERY_SHAPE,
            "structured search k must be greater than zero",
        ));
    }
    if request.slots.is_empty() {
        return Err(sextant_error(
            CALYX_SEXTANT_QUERY_SHAPE,
            "structured search requires at least one slot",
        ));
    }
    let mut seen = BTreeSet::new();
    for slot in &request.slots {
        if !seen.insert(*slot) {
            return Err(sextant_error(
                CALYX_SEXTANT_QUERY_SHAPE,
                format!("duplicate structured search slot {slot}"),
            ));
        }
    }
    Ok(())
}

fn query_vectors_for_slots(
    query: &Constellation,
    slots: &[SlotId],
) -> Result<BTreeMap<SlotId, SlotVector>> {
    let mut vectors = BTreeMap::new();
    for slot in slots {
        let vector = query.slots.get(slot).ok_or_else(|| {
            sextant_error(
                CALYX_SEXTANT_VECTOR_SHAPE,
                format!("query constellation {} lacks slot {slot}", query.cx_id),
            )
        })?;
        match vector {
            SlotVector::Dense { .. } | SlotVector::Multi { .. } => {
                vectors.insert(*slot, vector.clone());
            }
            SlotVector::Sparse { .. } | SlotVector::Absent { .. } => {
                return Err(sextant_error(
                    CALYX_SEXTANT_VECTOR_SHAPE,
                    format!("structured search slot {slot} requires dense or multi query vector"),
                ));
            }
        }
    }
    Ok(vectors)
}

fn build_indexes<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    request: &StructuredSearchRequest,
    query_vectors: &BTreeMap<SlotId, SlotVector>,
) -> Result<(
    SlotIndexMap,
    BTreeMap<CxId, Constellation>,
    usize,
    BTreeMap<SlotId, usize>,
    usize,
)>
where
    C: Clock,
{
    let indexes = SlotIndexMap::new();
    for (slot, vector) in query_vectors {
        match vector {
            SlotVector::Dense { dim, .. } => indexes.register(HnswIndex::new(
                *slot,
                *dim,
                request.seed ^ u64::from(slot.get()),
            ))?,
            SlotVector::Multi { token_dim, .. } => {
                indexes.register(MaxSimIndex::new(*slot, *token_dim))?
            }
            SlotVector::Sparse { .. } | SlotVector::Absent { .. } => unreachable!(),
        }
    }
    let base_rows = vault.scan_cf_at(snapshot, ColumnFamily::Base)?;
    let mut docs = BTreeMap::new();
    let mut indexed_counts = request
        .slots
        .iter()
        .map(|slot| (*slot, 0_usize))
        .collect::<BTreeMap<_, _>>();
    let mut indexed_constellations = BTreeSet::new();
    for (_, base_bytes) in &base_rows {
        let base = encode::decode_constellation_base(base_bytes)?;
        let cx = vault.get(base.cx_id, snapshot)?;
        let mut inserted_any = false;
        for slot in &request.slots {
            let Some(vector) = cx.slots.get(slot) else {
                continue;
            };
            if insert_candidate_slot(
                &indexes,
                *slot,
                cx.cx_id,
                vector,
                &query_vectors[slot],
                snapshot,
            )? {
                *indexed_counts.entry(*slot).or_default() += 1;
                inserted_any = true;
            }
        }
        if inserted_any {
            indexed_constellations.insert(cx.cx_id);
        }
        docs.insert(cx.cx_id, cx);
    }
    for slot in &request.slots {
        indexes.set_base_seq(*slot, snapshot)?;
    }
    Ok((
        indexes,
        docs,
        base_rows.len(),
        indexed_counts,
        indexed_constellations.len(),
    ))
}

fn insert_candidate_slot(
    indexes: &SlotIndexMap,
    slot: SlotId,
    cx_id: CxId,
    candidate: &SlotVector,
    query: &SlotVector,
    snapshot: Seq,
) -> Result<bool> {
    match (query, candidate) {
        (
            SlotVector::Dense { dim, .. },
            SlotVector::Dense {
                dim: candidate_dim, ..
            },
        ) => {
            if dim != candidate_dim {
                return Err(sextant_error(
                    CALYX_SEXTANT_VECTOR_SHAPE,
                    format!(
                        "slot {slot} candidate dim {candidate_dim} does not match query dim {dim}"
                    ),
                ));
            }
            indexes.insert(slot, cx_id, candidate.clone(), snapshot)?;
            Ok(true)
        }
        (
            SlotVector::Multi { token_dim, .. },
            SlotVector::Multi {
                token_dim: candidate_dim,
                ..
            },
        ) => {
            if token_dim != candidate_dim {
                return Err(sextant_error(
                    CALYX_SEXTANT_VECTOR_SHAPE,
                    format!(
                        "slot {slot} candidate token_dim {candidate_dim} does not match query token_dim {token_dim}"
                    ),
                ));
            }
            indexes.insert(slot, cx_id, candidate.clone(), snapshot)?;
            Ok(true)
        }
        (_, SlotVector::Absent { .. }) => Ok(false),
        _ => Err(sextant_error(
            CALYX_SEXTANT_VECTOR_SHAPE,
            format!("slot {slot} candidate vector shape conflicts with query vector shape"),
        )),
    }
}

fn per_slot_search(
    indexes: &SlotIndexMap,
    query_vectors: &BTreeMap<SlotId, SlotVector>,
    request: &StructuredSearchRequest,
) -> Result<BTreeMap<SlotId, Vec<crate::index::IndexSearchHit>>> {
    let search_k = request.k.saturating_add(usize::from(request.exclude_query));
    let mut per_slot_hits = BTreeMap::new();
    for slot in &request.slots {
        let hits = indexes.search(*slot, &query_vectors[slot], search_k, request.ef)?;
        per_slot_hits.insert(*slot, hits);
    }
    Ok(per_slot_hits)
}

fn attach_stored_hit_state(
    hits: &mut [Hit],
    docs: &BTreeMap<CxId, Constellation>,
    snapshot: Seq,
) -> Result<()> {
    for hit in hits {
        let cx = docs.get(&hit.cx_id).ok_or_else(|| {
            sextant_error(
                CALYX_SEXTANT_CX_MISSING,
                format!("hit {} missing from structured search docs", hit.cx_id),
            )
        })?;
        hit.provenance = cx.provenance.clone();
        hit.provenance_source = ProvenanceSource::Stored;
        hit.freshness = FreshnessTag::fresh(snapshot);
        hit.event_time_secs =
            if cx.metadata_value(METADATA_TEMPORAL_LANE_STATE) == Some(TEMPORAL_LANE_INACTIVE) {
                None
            } else {
                cx.source_event_time_secs()
                    .or_else(|| event_time_secs_from_ts(cx.created_at))
            };
        if let Some(explain) = &mut hit.explain {
            explain.provenance_hex = hex32(&hit.provenance.hash);
            explain.per_lens_count = hit.per_lens.len();
        }
    }
    Ok(())
}

fn renumber_hits(hits: &mut [Hit]) {
    for (idx, hit) in hits.iter_mut().enumerate() {
        hit.rank = idx + 1;
    }
}

fn persist_row<C>(
    vault: &AsterVault<C>,
    key: Vec<u8>,
    row: StructuredSearchRow,
    source_snapshot: Seq,
) -> Result<StructuredSearchRun>
where
    C: Clock,
{
    let bytes = encode_row(&row)?;
    let row_blake3 = blake3::hash(&bytes).to_hex().to_string();
    let payload = StructuredSearchLedgerPayload {
        schema: STRUCTURED_SEARCH_SCHEMA,
        event: "structured_search_materialized",
        search_id: &row.search_id,
        query_cx_id: row.query_cx_id,
        source_snapshot_seq: source_snapshot,
        slots: &row.slots,
        k: row.k,
        hit_count: row.hits.len(),
        row_digest: &row_blake3,
    };
    let payload = serde_json::to_vec(&payload).map_err(|error| {
        sextant_error(
            CALYX_SEXTANT_STRUCTURED_SEARCH_READBACK,
            format!("encode structured-search ledger payload: {error}"),
        )
    })?;
    RedactionPolicy::check_payload(&payload)?;
    let write_seq = vault.write_cf_batch_with_ledger_entry(
        [(ColumnFamily::Graph, key.clone(), bytes.clone())],
        EntryKind::Answer,
        SubjectId::Query(blake3::hash(&key).as_bytes().to_vec()),
        payload,
        ActorId::Service(STRUCTURED_SEARCH_ACTOR.to_string()),
    )?;
    vault.flush()?;
    let readback = vault
        .read_cf_at(write_seq, ColumnFamily::Graph, &key)?
        .ok_or_else(|| readback_error("structured-search Graph row missing after write"))?;
    if readback != bytes {
        return Err(readback_error(
            "structured-search Graph row bytes differed after write",
        ));
    }
    let ledger_rows_at_write = vault.scan_cf_at(write_seq, ColumnFamily::Ledger)?.len();
    Ok(StructuredSearchRun {
        key_hex: hex_bytes(&key),
        key,
        write_seq,
        row,
        graph_bytes_len: bytes.len(),
        graph_bytes_blake3: row_blake3,
        ledger_rows_at_write,
    })
}

fn row_preimage_digest(row: &StructuredSearchRow) -> Result<String> {
    let mut clone = row.clone();
    clone.lowered_artifact.row_preimage_blake3.clear();
    Ok(blake3::hash(&encode_row(&clone)?).to_hex().to_string())
}

fn encode_row(row: &StructuredSearchRow) -> Result<Vec<u8>> {
    serde_json::to_vec_pretty(row).map_err(|error| {
        sextant_error(
            CALYX_SEXTANT_STRUCTURED_SEARCH_READBACK,
            format!("encode structured-search row: {error}"),
        )
    })
}

fn decode_row(bytes: &[u8]) -> Result<StructuredSearchRow> {
    serde_json::from_slice(bytes).map_err(|error| {
        sextant_error(
            CALYX_SEXTANT_STRUCTURED_SEARCH_READBACK,
            format!("decode structured-search row: {error}"),
        )
    })
}

fn readback_error(message: impl Into<String>) -> calyx_core::CalyxError {
    sextant_error(CALYX_SEXTANT_STRUCTURED_SEARCH_READBACK, message)
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
