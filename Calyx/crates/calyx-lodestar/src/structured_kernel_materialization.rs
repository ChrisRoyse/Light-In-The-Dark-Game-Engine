//! Durable structured-data grounding-kernel materialization from Aster Graph CF.

use std::collections::BTreeMap;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::plain_graph::PlainGraph;
use calyx_aster::vault::AsterVault;
use calyx_core::{AnchorKind, Clock, CxId, Result as CoreResult, Seq};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::aster_bridge::AsterAssocNodeProps;
use crate::{
    AnswerPath, Kernel, KernelGraphParams, KernelIndex, KernelParams, KernelVectorRow,
    LodestarError, Result, build_kernel_index, build_kernel_pipeline, kernel_answer, kernel_search,
};

const ACTOR: &str = "calyx-lodestar-structured-grounding-kernel";
const KEY_PREFIX: &[u8] = b"structured-grounding-kernel/v1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredGroundingKernelConfig {
    pub collection: String,
    pub corpus_shard: String,
    pub panel_version: u64,
    pub built_at_millis: u64,
    pub anchor_kind: AnchorKind,
    pub max_nodes: usize,
    pub max_answer_hops: usize,
    pub kernel_graph: KernelGraphParams,
}

impl Default for StructuredGroundingKernelConfig {
    fn default() -> Self {
        Self {
            collection: "structured-world".to_string(),
            corpus_shard: "structured-world".to_string(),
            panel_version: 1,
            built_at_millis: 0,
            anchor_kind: AnchorKind::Label("grounded".to_string()),
            max_nodes: 20_000,
            max_answer_hops: 3,
            kernel_graph: KernelGraphParams::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredGroundingKernelIndex {
    pub kernel_id: CxId,
    pub dim: usize,
    pub rows: Vec<KernelVectorRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredGroundingKernelProbe {
    pub query_cx_id: CxId,
    pub top_hit: CxId,
    pub top_score: f32,
    pub answer_path: AnswerPath,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredGroundingKernelRow {
    pub schema: String,
    pub issue: u64,
    pub collection: String,
    pub source_snapshot_seq: Seq,
    pub written_at_seq: Seq,
    pub graph_node_count: usize,
    pub graph_edge_count: usize,
    pub anchor_count: usize,
    pub kernel: Kernel,
    pub index: StructuredGroundingKernelIndex,
    pub probe: StructuredGroundingKernelProbe,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredGroundingKernelRun {
    pub key: Vec<u8>,
    pub source_snapshot_seq: Seq,
    pub write_seq: Seq,
    pub row: StructuredGroundingKernelRow,
    pub kernel_value_blake3: String,
}

pub fn structured_grounding_kernel_key(
    config: &StructuredGroundingKernelConfig,
) -> Result<Vec<u8>> {
    validate_config(config)?;
    let mut key = Vec::new();
    key.extend_from_slice(KEY_PREFIX);
    push_len_prefixed(&mut key, config.collection.as_bytes());
    push_len_prefixed(&mut key, config.corpus_shard.as_bytes());
    push_len_prefixed(&mut key, config.anchor_kind.grounding_key().as_bytes());
    key.extend_from_slice(&config.panel_version.to_be_bytes());
    Ok(key)
}

pub fn materialize_structured_grounding_kernel<C>(
    vault: &AsterVault<C>,
    config: StructuredGroundingKernelConfig,
) -> Result<StructuredGroundingKernelRun>
where
    C: Clock,
{
    validate_config(&config)?;
    let source_snapshot_seq = vault.latest_seq();
    let graph_store = PlainGraph::new(vault, &config.collection)?;
    let graph = graph_store.assoc_graph(source_snapshot_seq)?;
    if graph.is_empty() {
        return Err(LodestarError::KernelEmptyGraph);
    }
    if graph.node_count() > config.max_nodes {
        return Err(LodestarError::KernelInvalidParams {
            detail: format!(
                "structured grounding kernel graph has {} nodes, exceeding max_nodes {}",
                graph.node_count(),
                config.max_nodes
            ),
        });
    }
    let source = read_node_props(&graph_store, source_snapshot_seq, graph.node_ids())?;
    let anchors = anchors_for(&source, &config.anchor_kind)?;
    let embeddings = embeddings_for(&source)?;
    let params = kernel_params(&config);
    let kernel = build_kernel_pipeline(&graph, &anchors, &params)?;
    if kernel.members.is_empty() {
        return Err(LodestarError::KernelEmptyResult);
    }
    let anchored_members = kernel
        .members
        .iter()
        .copied()
        .filter(|member| anchors.contains(member))
        .collect::<Vec<_>>();
    if anchored_members.is_empty() {
        return Err(LodestarError::KernelNoAnchoredNode);
    }
    let index = build_kernel_index(&kernel, &embeddings)?;
    let probe = probe_index_and_answer(
        &index,
        &graph,
        &embeddings,
        anchored_members[0],
        &anchored_members,
        config.max_answer_hops,
    )?;
    let key = structured_grounding_kernel_key(&config)?;
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    let row = StructuredGroundingKernelRow {
        schema: "calyx.structured_grounding_kernel.v1".to_string(),
        issue: 1399,
        collection: config.collection.clone(),
        source_snapshot_seq,
        written_at_seq: predicted_write_seq,
        graph_node_count: graph.node_count(),
        graph_edge_count: graph.edge_count(),
        anchor_count: anchors.len(),
        kernel: kernel.clone(),
        index: StructuredGroundingKernelIndex {
            kernel_id: kernel.kernel_id,
            dim: index.dim,
            rows: index.rows().to_vec(),
        },
        probe,
    };
    let value = serde_json::to_vec(&row).map_err(codec_error)?;
    let write_seq = vault.write_cf_batch_with_ledger_entry(
        [(ColumnFamily::Kernel, key.clone(), value.clone())],
        EntryKind::Kernel,
        SubjectId::Kernel(subject_hash(&key, &row)),
        ledger_payload(&row)?,
        ActorId::Service(ACTOR.to_string()),
    )?;
    vault.flush()?;
    let readback = read_structured_grounding_kernel_at(vault, write_seq, &key)?.ok_or(
        LodestarError::KernelNotFound {
            kernel_id: kernel.kernel_id,
        },
    )?;
    if readback != row {
        return Err(LodestarError::KernelArtifactCodec {
            detail: "structured grounding kernel readback differed".to_string(),
        });
    }
    verify_persisted_index(&readback)?;
    Ok(StructuredGroundingKernelRun {
        key,
        source_snapshot_seq,
        write_seq,
        row,
        kernel_value_blake3: blake3::hash(&value).to_hex().to_string(),
    })
}

pub fn read_structured_grounding_kernel_at<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
) -> Result<Option<StructuredGroundingKernelRow>>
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

fn read_node_props<'a, C: Clock>(
    graph: &PlainGraph<'a, C>,
    snapshot: Seq,
    ids: impl Iterator<Item = CxId>,
) -> Result<BTreeMap<CxId, AsterAssocNodeProps>> {
    let mut out = BTreeMap::new();
    for id in ids {
        let bytes =
            graph
                .get_node(snapshot, id)?
                .ok_or_else(|| LodestarError::KernelInvalidParams {
                    detail: format!("graph node {id} disappeared at snapshot {snapshot}"),
                })?;
        let props: AsterAssocNodeProps = serde_json::from_slice(&bytes).map_err(codec_error)?;
        out.insert(id, props);
    }
    Ok(out)
}

fn anchors_for(
    source: &BTreeMap<CxId, AsterAssocNodeProps>,
    anchor: &AnchorKind,
) -> Result<Vec<CxId>> {
    let anchors = source
        .iter()
        .filter_map(|(id, props)| props.anchors.contains(anchor).then_some(*id))
        .collect::<Vec<_>>();
    if anchors.is_empty() {
        return Err(LodestarError::KernelNoAnchoredNode);
    }
    Ok(anchors)
}

fn embeddings_for(
    source: &BTreeMap<CxId, AsterAssocNodeProps>,
) -> Result<BTreeMap<CxId, Vec<f32>>> {
    let mut embeddings = BTreeMap::new();
    for (id, props) in source {
        let vector = props
            .embedding
            .clone()
            .ok_or(LodestarError::KernelEmbeddingMissing { cx_id: *id })?;
        if vector.is_empty() || vector.iter().any(|value| !value.is_finite()) {
            return Err(LodestarError::KernelInvalidParams {
                detail: format!("embedding for {id} must be non-empty and finite"),
            });
        }
        embeddings.insert(*id, vector);
    }
    Ok(embeddings)
}

fn probe_index_and_answer(
    index: &KernelIndex,
    graph: &calyx_paths::AssocGraph,
    embeddings: &BTreeMap<CxId, Vec<f32>>,
    query: CxId,
    anchored_members: &[CxId],
    max_hops: usize,
) -> Result<StructuredGroundingKernelProbe> {
    let query_vec = embeddings
        .get(&query)
        .ok_or(LodestarError::KernelEmbeddingMissing { cx_id: query })?;
    let hits = kernel_search(index, query_vec, 1)?;
    let (top_hit, top_score) = hits
        .first()
        .copied()
        .ok_or(LodestarError::KernelEmptyResult)?;
    if top_hit != query {
        return Err(LodestarError::KernelIndexBuild {
            detail: format!("self probe {query} returned top hit {top_hit}"),
        });
    }
    let answer_path = kernel_answer(index, graph, query, query_vec, anchored_members, max_hops)?;
    Ok(StructuredGroundingKernelProbe {
        query_cx_id: query,
        top_hit,
        top_score,
        answer_path,
    })
}

fn verify_persisted_index(row: &StructuredGroundingKernelRow) -> Result<()> {
    let index = KernelIndex::from_vector_rows(row.kernel.kernel_id, row.index.rows.clone())?;
    if index.dim != row.index.dim || index.rows().len() != row.index.rows.len() {
        return Err(LodestarError::KernelIndexCodec {
            detail: "persisted structured kernel index dimensions differed".to_string(),
        });
    }
    Ok(())
}

fn validate_config(config: &StructuredGroundingKernelConfig) -> Result<()> {
    if config.collection.trim().is_empty()
        || config.corpus_shard.trim().is_empty()
        || config.panel_version == 0
        || config.max_nodes == 0
    {
        return Err(LodestarError::KernelInvalidParams {
            detail: "structured grounding kernel requires collection, corpus_shard, panel_version > 0, and max_nodes > 0".to_string(),
        });
    }
    Ok(())
}

fn kernel_params(config: &StructuredGroundingKernelConfig) -> KernelParams {
    KernelParams {
        panel_version: config.panel_version,
        anchor_kind: Some(config.anchor_kind.grounding_key()),
        corpus_shard_hash: *blake3::hash(config.corpus_shard.as_bytes()).as_bytes(),
        built_at_millis: config.built_at_millis,
        kernel_graph: config.kernel_graph.clone(),
        ..KernelParams::default()
    }
}

fn ledger_payload(row: &StructuredGroundingKernelRow) -> CoreResult<Vec<u8>> {
    let value = serde_json::to_vec(&json!({
        "mode": "gk",
        "collection": row.collection,
        "nodes": row.graph_node_count,
        "edges": row.graph_edge_count,
        "members": row.kernel.members.len(),
        "index_rows": row.index.rows.len(),
        "kernel": row.kernel.kernel_id.to_string(),
    }))
    .map_err(|error| {
        calyx_core::CalyxError::aster_corrupt_shard(format!("encode kernel ledger: {error}"))
    })?;
    RedactionPolicy::check_payload(&value)?;
    Ok(value)
}

fn subject_hash(key: &[u8], row: &StructuredGroundingKernelRow) -> Vec<u8> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(key);
    hasher.update(row.kernel.kernel_id.as_bytes());
    for member in &row.kernel.members {
        hasher.update(member.as_bytes());
    }
    hasher.finalize().as_bytes().to_vec()
}

fn push_len_prefixed(key: &mut Vec<u8>, value: &[u8]) {
    key.extend_from_slice(&(value.len() as u32).to_be_bytes());
    key.extend_from_slice(value);
}

fn codec_error(error: serde_json::Error) -> LodestarError {
    LodestarError::KernelArtifactCodec {
        detail: format!("structured grounding kernel JSON codec: {error}"),
    }
}
