//! Grounded design-assistant answer/define reports over structured world kernels.

use calyx_aster::cf::ColumnFamily;
use calyx_aster::plain_graph::PlainGraph;
use calyx_aster::vault::AsterVault;
use calyx_core::{AnchorKind, Clock, CxId, Result as CoreResult, Seq};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::aster_bridge::AsterAssocNodeProps;
use crate::{
    AnswerPath, KernelIndex, LodestarError, Result, kernel_answer_with_vault_ledger, kernel_search,
    read_structured_grounding_kernel_at,
};

const ACTOR: &str = "calyx-lodestar-structured-world-qa";
const KEY_PREFIX: &[u8] = b"structured-world-qa/v1";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredWorldQaConfig {
    pub collection: String,
    pub kernel_key: Vec<u8>,
    pub query_cx_id: CxId,
    pub define_cx_id: CxId,
    pub max_answer_hops: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredWorldQaAnswer {
    pub answer: String,
    pub kernel_cx_ids: Vec<CxId>,
    pub path: AnswerPath,
    pub recall: f32,
    pub gaps: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredWorldDefinitionTerm {
    pub key: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredWorldDefinition {
    pub cx_id: CxId,
    pub label: String,
    pub kind: String,
    pub anchors: Vec<AnchorKind>,
    pub terms: Vec<StructuredWorldDefinitionTerm>,
    pub nearest_kernel_cx_id: CxId,
    pub nearest_kernel_score: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredWorldQaRow {
    pub schema: String,
    pub issue: u64,
    pub collection: String,
    pub source_snapshot_seq: Seq,
    pub written_at_seq: Seq,
    pub kernel_key_blake3: String,
    pub kernel_row_written_at_seq: Seq,
    pub graph_node_count: usize,
    pub graph_edge_count: usize,
    pub answer: StructuredWorldQaAnswer,
    pub definition: StructuredWorldDefinition,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredWorldQaRun {
    pub key: Vec<u8>,
    pub source_snapshot_seq: Seq,
    pub write_seq: Seq,
    pub row: StructuredWorldQaRow,
    pub value_blake3: String,
}

pub fn structured_world_qa_key(config: &StructuredWorldQaConfig) -> Result<Vec<u8>> {
    validate_config(config)?;
    let mut key = Vec::new();
    key.extend_from_slice(KEY_PREFIX);
    push_len_prefixed(&mut key, config.collection.as_bytes());
    key.extend_from_slice(blake3::hash(&config.kernel_key).as_bytes());
    key.extend_from_slice(config.query_cx_id.as_bytes());
    key.extend_from_slice(config.define_cx_id.as_bytes());
    key.extend_from_slice(&(config.max_answer_hops as u64).to_be_bytes());
    Ok(key)
}

pub fn materialize_structured_world_qa<C>(
    vault: &AsterVault<C>,
    config: StructuredWorldQaConfig,
) -> Result<StructuredWorldQaRun>
where
    C: Clock,
{
    validate_config(&config)?;
    let source_snapshot_seq = vault.latest_seq();
    let kernel_row =
        read_structured_grounding_kernel_at(vault, source_snapshot_seq, &config.kernel_key)?
            .ok_or_else(|| LodestarError::KernelWorldQaNotFound {
                detail: "structured grounding kernel row was not found for configured key"
                    .to_string(),
            })?;
    if kernel_row.collection != config.collection {
        return Err(LodestarError::KernelInvalidParams {
            detail: format!(
                "kernel row collection {} does not match requested collection {}",
                kernel_row.collection, config.collection
            ),
        });
    }

    let graph_store = PlainGraph::new(vault, &config.collection)?;
    let graph = graph_store.assoc_graph(source_snapshot_seq)?;
    if graph.is_empty() {
        return Err(LodestarError::KernelEmptyGraph);
    }
    let index =
        KernelIndex::from_vector_rows(kernel_row.index.kernel_id, kernel_row.index.rows.clone())?;
    let query_props = read_node_props(&graph_store, source_snapshot_seq, config.query_cx_id)?;
    let define_props = read_node_props(&graph_store, source_snapshot_seq, config.define_cx_id)?;
    let definition = define_node(&index, config.define_cx_id, &define_props)?;
    let query_vec = embedding_for(config.query_cx_id, &query_props)?;
    let anchored_kernel_nodes = kernel_row.kernel.members.clone();
    if anchored_kernel_nodes.is_empty() {
        return Err(LodestarError::KernelEmptyResult);
    }

    let path = kernel_answer_with_vault_ledger(
        vault,
        &index,
        &graph,
        config.query_cx_id,
        query_vec,
        &anchored_kernel_nodes,
        config.max_answer_hops,
    )?;
    let query_label = label_for(config.query_cx_id, &query_props);
    let answer = StructuredWorldQaAnswer {
        answer: answer_text(&query_label, &path.anchor_kernel_node, path.hops.len()),
        kernel_cx_ids: anchored_kernel_nodes,
        path,
        recall: kernel_row.kernel.recall.ratio,
        gaps: grounding_gaps(kernel_row.graph_node_count, kernel_row.anchor_count),
    };

    let key = structured_world_qa_key(&config)?;
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    let row = StructuredWorldQaRow {
        schema: "calyx.structured_world_qa.v1".to_string(),
        issue: 1400,
        collection: config.collection,
        source_snapshot_seq,
        written_at_seq: predicted_write_seq,
        kernel_key_blake3: blake3::hash(&config.kernel_key).to_hex().to_string(),
        kernel_row_written_at_seq: kernel_row.written_at_seq,
        graph_node_count: graph.node_count(),
        graph_edge_count: graph.edge_count(),
        answer,
        definition,
    };
    let value = serde_json::to_vec(&row).map_err(codec_error)?;
    let write_seq = vault.write_cf_batch_with_ledger_entry(
        [(ColumnFamily::Kernel, key.clone(), value.clone())],
        EntryKind::Answer,
        SubjectId::Query(config.query_cx_id.as_bytes().to_vec()),
        ledger_payload(&row)?,
        ActorId::Service(ACTOR.to_string()),
    )?;
    vault.flush()?;
    let readback = read_structured_world_qa_at(vault, write_seq, &key)?.ok_or_else(|| {
        LodestarError::KernelWorldQaNotFound {
            detail: "structured world QA row was absent after write".to_string(),
        }
    })?;
    if readback != row {
        return Err(LodestarError::KernelArtifactCodec {
            detail: "structured world QA readback differed".to_string(),
        });
    }
    Ok(StructuredWorldQaRun {
        key,
        source_snapshot_seq,
        write_seq,
        row,
        value_blake3: blake3::hash(&value).to_hex().to_string(),
    })
}

pub fn read_structured_world_qa_at<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
) -> Result<Option<StructuredWorldQaRow>>
where
    C: Clock,
{
    let Some(bytes) = vault.read_cf_at(snapshot, ColumnFamily::Kernel, key)? else {
        return Ok(None);
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(codec_error)
}

fn read_node_props<C: Clock>(
    graph: &PlainGraph<'_, C>,
    snapshot: Seq,
    cx_id: CxId,
) -> Result<AsterAssocNodeProps> {
    let bytes =
        graph
            .get_node(snapshot, cx_id)?
            .ok_or_else(|| LodestarError::KernelInvalidParams {
                detail: format!("structured world node {cx_id} is absent at snapshot {snapshot}"),
            })?;
    serde_json::from_slice(&bytes).map_err(codec_error)
}

fn define_node(
    index: &KernelIndex,
    cx_id: CxId,
    props: &AsterAssocNodeProps,
) -> Result<StructuredWorldDefinition> {
    let label = required_metadata(cx_id, props, "label")?.to_string();
    let kind = required_metadata(cx_id, props, "kind")?.to_string();
    let vector = embedding_for(cx_id, props)?;
    let (nearest_kernel_cx_id, nearest_kernel_score) = kernel_search(index, vector, 1)?
        .first()
        .copied()
        .ok_or(LodestarError::KernelEmptyResult)?;
    let terms = props
        .metadata
        .iter()
        .map(|(key, value)| StructuredWorldDefinitionTerm {
            key: key.clone(),
            value: value.clone(),
        })
        .collect();
    Ok(StructuredWorldDefinition {
        cx_id,
        label,
        kind,
        anchors: props.anchors.clone(),
        terms,
        nearest_kernel_cx_id,
        nearest_kernel_score,
    })
}

fn required_metadata<'a>(
    cx_id: CxId,
    props: &'a AsterAssocNodeProps,
    field: &'static str,
) -> Result<&'a str> {
    props
        .metadata
        .get(field)
        .map(String::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or(LodestarError::KernelDefineFieldMissing { cx_id, field })
}

fn embedding_for(cx_id: CxId, props: &AsterAssocNodeProps) -> Result<&[f32]> {
    let vector = props
        .embedding
        .as_deref()
        .ok_or(LodestarError::KernelEmbeddingMissing { cx_id })?;
    if vector.is_empty() || vector.iter().any(|value| !value.is_finite()) {
        return Err(LodestarError::KernelInvalidParams {
            detail: format!("embedding for {cx_id} must be non-empty and finite"),
        });
    }
    Ok(vector)
}

fn answer_text(query_label: &str, anchor: &CxId, hop_count: usize) -> String {
    format!("grounded design answer for {query_label} via kernel {anchor} in {hop_count} hops")
}

fn label_for(cx_id: CxId, props: &AsterAssocNodeProps) -> String {
    props
        .metadata
        .get("label")
        .cloned()
        .unwrap_or_else(|| cx_id.to_string())
}

fn grounding_gaps(graph_node_count: usize, anchor_count: usize) -> Vec<String> {
    let gap_count = graph_node_count.saturating_sub(anchor_count);
    (gap_count > 0)
        .then(|| format!("grounding_gaps:{gap_count}"))
        .into_iter()
        .collect()
}

fn validate_config(config: &StructuredWorldQaConfig) -> Result<()> {
    if config.collection.trim().is_empty()
        || config.kernel_key.is_empty()
        || config.max_answer_hops == 0
    {
        return Err(LodestarError::KernelInvalidParams {
            detail: "structured world QA requires collection, kernel_key, and max_answer_hops > 0"
                .to_string(),
        });
    }
    Ok(())
}

fn ledger_payload(row: &StructuredWorldQaRow) -> CoreResult<Vec<u8>> {
    let value = serde_json::to_vec(&json!({
        "mode": "world_qa",
        "collection": row.collection,
        "query": row.answer.path.query_cx.to_string(),
        "define": row.definition.cx_id.to_string(),
        "anchor": row.answer.path.anchor_kernel_node.to_string(),
        "hops": row.answer.path.hops.len(),
        "kernel_members": row.answer.kernel_cx_ids.len(),
    }))
    .map_err(|error| {
        calyx_core::CalyxError::aster_corrupt_shard(format!("encode world QA ledger: {error}"))
    })?;
    RedactionPolicy::check_payload(&value)?;
    Ok(value)
}

fn push_len_prefixed(key: &mut Vec<u8>, value: &[u8]) {
    key.extend_from_slice(&(value.len() as u32).to_be_bytes());
    key.extend_from_slice(value);
}

fn codec_error(error: serde_json::Error) -> LodestarError {
    LodestarError::KernelArtifactCodec {
        detail: format!("structured world QA JSON codec: {error}"),
    }
}
