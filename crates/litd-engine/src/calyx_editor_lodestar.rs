//! Real Lodestar graph-kernel answers over the persisted world semantic corpus.

use std::collections::{BTreeMap, BTreeSet};

use calyx_core::{CxId, FixedClock};
use calyx_ledger::{LedgerAppender, MemoryLedgerStore};
use calyx_lodestar::{
    KernelGraphParams, KernelParams, build_kernel_index, build_kernel_pipeline,
    kernel_answer_with_ledger,
};
use calyx_paths::AssocGraph;

use crate::calyx_editor_intelligence::{
    EngineEditorIntelligenceError, EngineEditorKernelAnswer, EngineEditorKernelAnswerRequest,
};
use crate::calyx_semantic::{
    EngineCalyxSemanticHit, EngineCalyxSemanticIndex, EngineCalyxSemanticRecord,
    query_engine_calyx_semantic_index,
};

const KERNEL_TARGET_FRACTION: f32 = 0.01;
const KERNEL_TARGET_BASIS_POINTS: u16 = 100;

pub(super) fn answer_from_world_kernel(
    index: &EngineCalyxSemanticIndex,
    request: &EngineEditorKernelAnswerRequest,
) -> Result<EngineEditorKernelAnswer, EngineEditorIntelligenceError> {
    let semantic =
        query_engine_calyx_semantic_index(index, &request.query, request.max_kernel_hits)?;
    if semantic.hits.len() < request.min_grounding_hits {
        return Ok(refused(index.records.len(), &semantic.hits));
    }

    let graph = world_assoc_graph(&index.records)?;
    let embeddings = corpus_embeddings(index)?;
    let anchors = embeddings.keys().copied().collect::<Vec<_>>();
    let target_fraction = kernel_target_fraction(index.records.len());
    let kernel = build_kernel_pipeline(
        &graph,
        &anchors,
        &KernelParams {
            panel_version: index.perspective_count as u64,
            anchor_kind: Some("world_corpus_provenance".to_string()),
            corpus_shard_hash: sha256_bytes(&index.index_fingerprint),
            built_at_millis: 0,
            kernel_graph: KernelGraphParams {
                target_fraction,
                ..KernelGraphParams::default()
            },
            ..KernelParams::default()
        },
    )
    .map_err(lodestar_failed)?;
    let kernel_index = build_kernel_index(&kernel, &embeddings).map_err(lodestar_failed)?;
    let query_hit = &semantic.hits[0];
    let query_cx = parse_cx(&query_hit.cx_id)?;
    let query_vector = hit_embedding(index, query_hit);
    let mut ledger = LedgerAppender::open(MemoryLedgerStore::default(), FixedClock::new(0))
        .map_err(|error| EngineEditorIntelligenceError::Lodestar {
            code: error.code.to_string(),
            reason: error.message,
        })?;
    let path = match kernel_answer_with_ledger(
        &kernel_index,
        &graph,
        query_cx,
        &query_vector,
        &kernel.members,
        index.records.len().max(1),
        &mut ledger,
    ) {
        Ok(path) => path,
        Err(error) if is_ungrounded(error.code()) => {
            return Ok(refused(index.records.len(), &semantic.hits));
        }
        Err(error) => return Err(lodestar_failed(error)),
    };
    let records = records_by_cx(&index.records)?;
    let mut path_ids = vec![path.anchor_kernel_node];
    path_ids.extend(path.hops.iter().map(|hop| hop.to));
    let association_path = path_ids
        .iter()
        .filter_map(|cx| records.get(cx).map(|record| record.key.clone()))
        .collect::<Vec<_>>();
    let answer = association_path
        .iter()
        .filter_map(|key| index.records.iter().find(|record| &record.key == key))
        .map(|record| format!("{} [{}]", record.display_name, record.key))
        .collect::<Vec<_>>()
        .join(" -> ");

    Ok(EngineEditorKernelAnswer {
        refused: false,
        refusal_code: None,
        answer,
        kernel_hit_count: semantic.hits.len(),
        kernel_content_ids: semantic.hits.iter().map(|hit| hit.key.clone()).collect(),
        provenance_refs: provenance(&semantic.hits),
        kernel_id: path.anchor_kernel_node.to_string() + ":" + &kernel.kernel_id.to_string(),
        corpus_record_count: index.records.len(),
        kernel_member_count: kernel.members.len(),
        kernel_target_basis_points: KERNEL_TARGET_BASIS_POINTS,
        query_content_id: query_hit.key.clone(),
        association_path,
        lodestar_ledger_refs: path
            .provenance
            .iter()
            .map(|reference| format!("{}#{}", reference.seq, hex(&reference.hash)))
            .collect(),
    })
}

fn kernel_target_fraction(record_count: usize) -> f32 {
    if record_count < 2 {
        KERNEL_TARGET_FRACTION
    } else {
        KERNEL_TARGET_FRACTION.max(2.0 / record_count as f32)
    }
}

fn refused(
    corpus_record_count: usize,
    hits: &[EngineCalyxSemanticHit],
) -> EngineEditorKernelAnswer {
    EngineEditorKernelAnswer {
        refused: true,
        refusal_code: Some("CALYX_KERNEL_UNGROUNDED".to_string()),
        answer: String::new(),
        kernel_hit_count: hits.len(),
        kernel_content_ids: hits.iter().map(|hit| hit.key.clone()).collect(),
        provenance_refs: Vec::new(),
        kernel_id: String::new(),
        corpus_record_count,
        kernel_member_count: 0,
        kernel_target_basis_points: KERNEL_TARGET_BASIS_POINTS,
        query_content_id: String::new(),
        association_path: Vec::new(),
        lodestar_ledger_refs: Vec::new(),
    }
}

fn world_assoc_graph(
    records: &[EngineCalyxSemanticRecord],
) -> Result<AssocGraph, EngineEditorIntelligenceError> {
    let mut builder = AssocGraph::builder();
    let parsed = records
        .iter()
        .map(|record| parse_cx(&record.cx_id).map(|cx| (record, cx)))
        .collect::<Result<Vec<_>, _>>()?;
    for (_, cx) in &parsed {
        builder.add_node(*cx, 1.0).map_err(lodestar_failed)?;
    }
    for (offset, (left, left_cx)) in parsed.iter().enumerate() {
        for (right, right_cx) in parsed.iter().skip(offset + 1) {
            let weight = association_weight(left, right);
            if weight > 0.0 {
                builder
                    .add_edge(*left_cx, *right_cx, weight)
                    .and_then(|builder| builder.add_edge(*right_cx, *left_cx, weight))
                    .map_err(lodestar_failed)?;
            }
        }
    }
    Ok(builder.build())
}

fn association_weight(left: &EngineCalyxSemanticRecord, right: &EngineCalyxSemanticRecord) -> f32 {
    let left_terms = record_terms(left);
    let right_terms = record_terms(right);
    let shared = left_terms.intersection(&right_terms).count();
    if shared == 0 {
        0.0
    } else {
        shared as f32 / left_terms.len().max(right_terms.len()).max(1) as f32
    }
}

fn record_terms(record: &EngineCalyxSemanticRecord) -> BTreeSet<&str> {
    record
        .perspective_terms
        .values()
        .flat_map(|terms| terms.keys().map(String::as_str))
        .collect()
}

fn corpus_embeddings(
    index: &EngineCalyxSemanticIndex,
) -> Result<BTreeMap<CxId, Vec<f32>>, EngineEditorIntelligenceError> {
    index
        .records
        .iter()
        .map(|record| Ok((parse_cx(&record.cx_id)?, record_embedding(index, record))))
        .collect()
}

fn record_embedding(
    index: &EngineCalyxSemanticIndex,
    record: &EngineCalyxSemanticRecord,
) -> Vec<f32> {
    index
        .perspective_roster
        .iter()
        .map(|perspective| {
            record
                .perspective_terms
                .get(&perspective.name)
                .map(|terms| terms.values().copied().sum::<u32>() as f32)
                .unwrap_or(0.0)
        })
        .collect()
}

fn hit_embedding(index: &EngineCalyxSemanticIndex, hit: &EngineCalyxSemanticHit) -> Vec<f32> {
    index
        .perspective_roster
        .iter()
        .map(|perspective| {
            hit.perspective_scores
                .get(&perspective.name)
                .copied()
                .unwrap_or(0) as f32
        })
        .collect()
}

fn records_by_cx(
    records: &[EngineCalyxSemanticRecord],
) -> Result<BTreeMap<CxId, &EngineCalyxSemanticRecord>, EngineEditorIntelligenceError> {
    records
        .iter()
        .map(|record| Ok((parse_cx(&record.cx_id)?, record)))
        .collect()
}

fn provenance(hits: &[EngineCalyxSemanticHit]) -> Vec<String> {
    hits.iter()
        .flat_map(|hit| hit.provenance_refs.iter())
        .map(|reference| format!("{}#{}", reference.source_path, reference.input_sha256))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn parse_cx(value: &str) -> Result<CxId, EngineEditorIntelligenceError> {
    value
        .parse()
        .map_err(|error| EngineEditorIntelligenceError::Lodestar {
            code: "CALYX_KERNEL_CORPUS_ID_INVALID".to_string(),
            reason: format!("invalid corpus cx_id {value}: {error}"),
        })
}

fn lodestar_failed(error: impl LodestarFailure) -> EngineEditorIntelligenceError {
    EngineEditorIntelligenceError::Lodestar {
        code: error.failure_code(),
        reason: error.to_string(),
    }
}

trait LodestarFailure: std::fmt::Display {
    fn failure_code(&self) -> String;
}

impl LodestarFailure for calyx_lodestar::LodestarError {
    fn failure_code(&self) -> String {
        self.code().to_string()
    }
}

impl LodestarFailure for calyx_paths::PathsError {
    fn failure_code(&self) -> String {
        self.code().to_string()
    }
}

fn is_ungrounded(code: &str) -> bool {
    matches!(
        code,
        "CALYX_KERNEL_NO_ANCHORED_NODE" | "CALYX_KERNEL_ANSWER_NO_PATH" | "CALYX_PATHS_MAX_HOPS"
    )
}

fn sha256_bytes(value: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(value.as_bytes()).into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
