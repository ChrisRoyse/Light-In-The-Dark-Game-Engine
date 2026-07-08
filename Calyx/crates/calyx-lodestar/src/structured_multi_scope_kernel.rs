//! Durable structured-data multi-scope kernel materialization over Aster graphs.

use std::collections::BTreeSet;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::AsterVault;
use calyx_core::{AnchorKind, Clock, Result as CoreResult, Seq};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    AsterAssocSnapshot, CacheStats, Kernel, KernelParams, LodestarError, Result, Scope, ScopeCache,
    anchors_for_scope, build_kernel, materialize_scope, scope_hash,
};

const ACTOR: &str = "calyx-lodestar-structured-multi-scope-kernel";
const KEY_PREFIX: &[u8] = b"structured-multi-scope-kernel/v1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredScopeKernelRequest {
    pub name: String,
    pub scope: Scope,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredMultiScopeKernelConfig {
    pub collection: String,
    pub anchor_kind: AnchorKind,
    pub params: KernelParams,
    pub scopes: Vec<StructuredScopeKernelRequest>,
    pub cache_capacity: usize,
    pub max_scope_nodes: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredScopeKernelRow {
    pub name: String,
    pub scope: Scope,
    pub scope_hash_blake3: String,
    pub node_count: usize,
    pub edge_count: usize,
    pub anchor_count: usize,
    pub kernel: Kernel,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredMultiScopeKernelRow {
    pub schema: String,
    pub issue: u64,
    pub collection: String,
    pub source_snapshot_seq: Seq,
    pub written_at_seq: Seq,
    pub panel_version: u64,
    pub scope_count: usize,
    pub cache_stats: CacheStats,
    pub scopes: Vec<StructuredScopeKernelRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredMultiScopeKernelRun {
    pub key: Vec<u8>,
    pub source_snapshot_seq: Seq,
    pub write_seq: Seq,
    pub row: StructuredMultiScopeKernelRow,
    pub value_blake3: String,
}

pub fn structured_multi_scope_kernel_key(
    config: &StructuredMultiScopeKernelConfig,
) -> Result<Vec<u8>> {
    validate_config(config)?;
    let mut key = Vec::new();
    key.extend_from_slice(KEY_PREFIX);
    push_len_prefixed(&mut key, config.collection.as_bytes());
    push_len_prefixed(&mut key, config.anchor_kind.grounding_key().as_bytes());
    key.extend_from_slice(&config.params.panel_version.to_be_bytes());
    key.extend_from_slice(&scope_set_hash(&config.scopes));
    Ok(key)
}

pub fn materialize_structured_multi_scope_kernels<C>(
    vault: &AsterVault<C>,
    config: StructuredMultiScopeKernelConfig,
) -> Result<StructuredMultiScopeKernelRun>
where
    C: Clock,
{
    validate_config(&config)?;
    let source_snapshot_seq = vault.latest_seq();
    let store = AsterAssocSnapshot::latest(vault, config.collection.clone())?;
    let mut cache = ScopeCache::new(config.cache_capacity);
    let mut scope_rows = Vec::with_capacity(config.scopes.len());
    for request in &config.scopes {
        let graph = materialize_scope(&request.scope, &store)?;
        if graph.node_count() > config.max_scope_nodes {
            return Err(LodestarError::KernelInvalidParams {
                detail: format!(
                    "scope {} has {} nodes, exceeding max_scope_nodes {}",
                    request.name,
                    graph.node_count(),
                    config.max_scope_nodes
                ),
            });
        }
        let anchors = anchors_for_scope(&request.scope, &store, Some(config.anchor_kind.clone()))?;
        let kernel = build_kernel(
            &store,
            request.scope.clone(),
            Some(config.anchor_kind.clone()),
            config.params.clone(),
            &mut cache,
        )?;
        scope_rows.push(StructuredScopeKernelRow {
            name: request.name.clone(),
            scope: request.scope.clone(),
            scope_hash_blake3: hex(&scope_hash(&request.scope)),
            node_count: graph.node_count(),
            edge_count: graph.edge_count(),
            anchor_count: anchors.len(),
            kernel,
        });
    }

    let key = structured_multi_scope_kernel_key(&config)?;
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    let row = StructuredMultiScopeKernelRow {
        schema: "calyx.structured_multi_scope_kernel.v1".to_string(),
        issue: 1402,
        collection: config.collection,
        source_snapshot_seq,
        written_at_seq: predicted_write_seq,
        panel_version: config.params.panel_version,
        scope_count: scope_rows.len(),
        cache_stats: cache.stats(),
        scopes: scope_rows,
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
    let readback =
        read_structured_multi_scope_kernel_at(vault, write_seq, &key)?.ok_or_else(|| {
            LodestarError::KernelWorldQaNotFound {
                detail: "structured multi-scope kernel row was absent after write".to_string(),
            }
        })?;
    if readback != row {
        return Err(LodestarError::KernelArtifactCodec {
            detail: "structured multi-scope kernel readback differed".to_string(),
        });
    }
    Ok(StructuredMultiScopeKernelRun {
        key,
        source_snapshot_seq,
        write_seq,
        row,
        value_blake3: blake3::hash(&value).to_hex().to_string(),
    })
}

pub fn read_structured_multi_scope_kernel_at<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
) -> Result<Option<StructuredMultiScopeKernelRow>>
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

fn validate_config(config: &StructuredMultiScopeKernelConfig) -> Result<()> {
    if config.collection.trim().is_empty()
        || config.scopes.is_empty()
        || config.cache_capacity == 0
        || config.max_scope_nodes == 0
        || config.params.panel_version == 0
    {
        return Err(LodestarError::KernelInvalidParams {
            detail: "structured multi-scope kernels require collection, non-empty scopes, cache_capacity > 0, max_scope_nodes > 0, and panel_version > 0".to_string(),
        });
    }
    let mut names = BTreeSet::new();
    for scope in &config.scopes {
        if scope.name.trim().is_empty() || !names.insert(scope.name.clone()) {
            return Err(LodestarError::KernelInvalidParams {
                detail: "structured multi-scope kernels require unique non-empty scope names"
                    .to_string(),
            });
        }
    }
    Ok(())
}

fn scope_set_hash(scopes: &[StructuredScopeKernelRequest]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"calyx-structured-multi-scope-kernel-scopes-v1");
    for scope in scopes {
        hasher.update(scope.name.as_bytes());
        hasher.update(&scope_hash(&scope.scope));
    }
    *hasher.finalize().as_bytes()
}

fn ledger_payload(row: &StructuredMultiScopeKernelRow) -> CoreResult<Vec<u8>> {
    let value = serde_json::to_vec(&json!({
        "mode": "multi_scope_kernel",
        "collection": row.collection,
        "scope_count": row.scope_count,
        "panel_version": row.panel_version,
        "kernel_sizes": row.scopes.iter().map(|scope| json!({
            "name": scope.name,
            "nodes": scope.node_count,
            "members": scope.kernel.members.len(),
            "anchors": scope.anchor_count,
        })).collect::<Vec<_>>(),
    }))
    .map_err(|error| {
        calyx_core::CalyxError::aster_corrupt_shard(format!(
            "encode multi-scope kernel ledger: {error}"
        ))
    })?;
    RedactionPolicy::check_payload(&value)?;
    Ok(value)
}

fn subject_hash(key: &[u8], row: &StructuredMultiScopeKernelRow) -> Vec<u8> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(key);
    for scope in &row.scopes {
        hasher.update(scope.name.as_bytes());
        hasher.update(scope.kernel.kernel_id.as_bytes());
        for member in &scope.kernel.members {
            hasher.update(member.as_bytes());
        }
    }
    hasher.finalize().as_bytes().to_vec()
}

fn push_len_prefixed(key: &mut Vec<u8>, value: &[u8]) {
    key.extend_from_slice(&(value.len() as u32).to_be_bytes());
    key.extend_from_slice(value);
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn codec_error(error: serde_json::Error) -> LodestarError {
    LodestarError::KernelArtifactCodec {
        detail: format!("structured multi-scope kernel JSON codec: {error}"),
    }
}
