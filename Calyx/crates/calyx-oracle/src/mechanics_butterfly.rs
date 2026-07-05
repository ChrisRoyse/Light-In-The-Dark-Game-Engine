//! Durable mechanics what-if consequence trees over Aster Graph rows.

mod types;

use std::collections::BTreeSet;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::plain_graph::PlainGraph;
use calyx_aster::vault::AsterVault;
use calyx_core::{AnchorValue, Clock, CxId, LedgerRef, Seq, content_address};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde_json::{Value, json};

use crate::butterfly::{HOP_ATTENUATION, MIN_CONFIDENCE_THRESHOLD};
use crate::{Consequence, ConsequenceTree, DomainId, OracleError};
pub use types::*;

const ACTOR: &str = "calyx-oracle-mechanics-butterfly";
const ISSUE: u64 = 1_406;

pub fn mechanics_consequence_tree_key(
    config: &MechanicsButterflyConfig,
) -> Result<Vec<u8>, OracleError> {
    validate_config(config)?;
    let mut key = Vec::new();
    key.extend_from_slice(MECHANICS_CONSEQUENCE_TREE_KEY_PREFIX);
    push_len_prefixed(&mut key, config.collection.as_bytes());
    push_len_prefixed(&mut key, config.domain.as_str().as_bytes());
    key.extend_from_slice(config.intervention.root_mechanic.as_bytes());
    push_len_prefixed(&mut key, config.intervention.field.as_bytes());
    key.extend_from_slice(&config.intervention.delta.to_bits().to_be_bytes());
    key.extend_from_slice(&config.intervention.confidence.to_bits().to_be_bytes());
    push_len_prefixed(&mut key, config.edge_type.as_bytes());
    key.push(config.max_depth);
    key.extend_from_slice(&(config.max_edges as u64).to_be_bytes());
    Ok(key)
}

pub fn materialize_mechanics_consequence_tree<C>(
    vault: &AsterVault<C>,
    config: MechanicsButterflyConfig,
) -> Result<MechanicsButterflyRun, OracleError>
where
    C: Clock,
{
    validate_config(&config)?;
    let source_snapshot_seq = vault.latest_seq();
    let graph = PlainGraph::new(vault, &config.collection).map_err(graph_runtime)?;
    let mut stats = MechanicsButterflyStats::default();
    let mut effects = Vec::new();
    let mut visited = BTreeSet::new();
    visited.insert(config.intervention.root_mechanic);
    let root_effect = PendingEffect {
        cx_id: config.intervention.root_mechanic,
        field: config.intervention.field.clone(),
        delta: config.intervention.delta,
        confidence: config.intervention.confidence,
        hop: 0,
    };
    let mut tree = build_tree(
        &graph,
        source_snapshot_seq,
        &config,
        root_effect,
        &mut visited,
        &mut stats,
        &mut effects,
    )?;
    if effects.is_empty() {
        return Err(OracleError::NoRecurrence {
            domain: config.domain.clone(),
        });
    }
    tree.max_depth = config.max_depth;
    let key = mechanics_consequence_tree_key(&config)?;
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    let lowered_artifact = lowered_artifact(&config, &tree, &stats, &effects);
    let row = MechanicsButterflyRow {
        schema: MECHANICS_CONSEQUENCE_TREE_SCHEMA.to_string(),
        issue: ISSUE,
        collection: config.collection.clone(),
        domain: config.domain.clone(),
        source_snapshot_seq,
        written_at_seq: predicted_write_seq,
        edge_type: config.edge_type.clone(),
        max_depth: config.max_depth,
        max_edges: config.max_edges,
        hop_attenuation: HOP_ATTENUATION,
        min_confidence_threshold: MIN_CONFIDENCE_THRESHOLD,
        intervention: config.intervention,
        stats,
        tree,
        effects,
        lowered_artifact,
    };
    let value = serde_json::to_vec(&row).map_err(codec_error)?;
    let write_seq = vault
        .write_cf_batch_with_ledger_entry(
            [(ColumnFamily::Graph, key.clone(), value.clone())],
            EntryKind::Answer,
            SubjectId::Query(subject_hash(&key, &row)),
            ledger_payload(&row)?,
            ActorId::Service(ACTOR.to_string()),
        )
        .map_err(|_| OracleError::LedgerWriteFailure)?;
    vault.flush().map_err(|_| OracleError::LedgerWriteFailure)?;
    let readback =
        read_mechanics_consequence_tree_at(vault, write_seq, &key)?.ok_or_else(|| {
            OracleError::ArtifactCodec {
                detail: "mechanics consequence row was absent after write".to_string(),
            }
        })?;
    if readback != row {
        return Err(OracleError::ArtifactCodec {
            detail: "mechanics consequence readback differed".to_string(),
        });
    }
    Ok(MechanicsButterflyRun {
        key,
        source_snapshot_seq,
        write_seq,
        row,
        value_digest_hex: hex_bytes(&content_address([value.as_slice()])),
    })
}

pub fn read_mechanics_consequence_tree_at<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
) -> Result<Option<MechanicsButterflyRow>, OracleError>
where
    C: Clock,
{
    let Some(bytes) = vault
        .read_cf_at(snapshot, ColumnFamily::Graph, key)
        .map_err(graph_runtime)?
    else {
        return Ok(None);
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(codec_error)
}

fn build_tree<C>(
    graph: &PlainGraph<'_, C>,
    snapshot: Seq,
    config: &MechanicsButterflyConfig,
    effect: PendingEffect,
    visited: &mut BTreeSet<CxId>,
    stats: &mut MechanicsButterflyStats,
    effects: &mut Vec<MechanicsEffectTrace>,
) -> Result<ConsequenceTree, OracleError>
where
    C: Clock,
{
    stats.nodes_visited += 1;
    let props = read_node_props(graph, snapshot, &config.collection, effect.cx_id)?;
    let mut node = ConsequenceTree {
        root: consequence(&config.domain, &props, &effect),
        children: Vec::new(),
        max_depth: config.max_depth,
    };
    if effect.hop >= config.max_depth {
        stats.depth_prunes += 1;
        return Ok(node);
    }
    let neighbors = graph
        .out_neighbors(
            snapshot,
            effect.cx_id,
            Some(config.edge_type.as_str()),
            config.max_edges.saturating_add(1),
        )
        .map_err(graph_runtime)?;
    for edge in neighbors {
        stats.edges_scanned += 1;
        if stats.edges_scanned as usize > config.max_edges {
            return Err(OracleError::MechanicGraphInvalid {
                detail: format!("mechanics graph exceeded max_edges {}", config.max_edges),
            });
        }
        let influence: MechanicsInfluenceEdge =
            serde_json::from_slice(&edge.value).map_err(|error| {
                OracleError::MechanicGraphInvalid {
                    detail: format!("decode mechanic influence edge: {error}"),
                }
            })?;
        validate_influence(&influence)?;
        if influence.source_field != effect.field {
            stats.field_mismatch_skips += 1;
            continue;
        }
        if !influence.grounded {
            return Err(OracleError::MechanicGraphInvalid {
                detail: format!(
                    "mechanic influence {} -> {} is not grounded",
                    effect.cx_id, edge.dst
                ),
            });
        }
        if visited.contains(&edge.dst) {
            stats.cycle_skips += 1;
            continue;
        }
        let predicted_delta = effect
            .delta
            .mul_add(influence.multiplier, influence.additive_delta);
        if !predicted_delta.is_finite() {
            return Err(OracleError::MechanicGraphInvalid {
                detail: "mechanic influence produced NaN or Inf delta".to_string(),
            });
        }
        let confidence = unit(effect.confidence * influence.confidence * HOP_ATTENUATION);
        if confidence < MIN_CONFIDENCE_THRESHOLD {
            stats.threshold_prunes += 1;
            continue;
        }
        let child_props = read_node_props(graph, snapshot, &config.collection, edge.dst)?;
        let child_effect = PendingEffect {
            cx_id: edge.dst,
            field: influence.target_field.clone(),
            delta: predicted_delta,
            confidence,
            hop: effect.hop.saturating_add(1),
        };
        effects.push(MechanicsEffectTrace {
            from: effect.cx_id,
            to: edge.dst,
            from_mechanic: props.mechanic_id.clone(),
            to_mechanic: child_props.mechanic_id,
            source_field: influence.source_field,
            target_field: influence.target_field,
            input_delta: effect.delta,
            predicted_delta,
            multiplier: influence.multiplier,
            additive_delta: influence.additive_delta,
            edge_confidence: influence.confidence,
            confidence,
            hop: child_effect.hop,
            rationale: influence.rationale,
        });
        stats.effects_emitted += 1;
        visited.insert(edge.dst);
        let child = build_tree(
            graph,
            snapshot,
            config,
            child_effect,
            visited,
            stats,
            effects,
        )?;
        visited.remove(&edge.dst);
        node.children.push(child);
    }
    Ok(node)
}

fn read_node_props<C>(
    graph: &PlainGraph<'_, C>,
    snapshot: Seq,
    collection: &str,
    cx_id: CxId,
) -> Result<MechanicsNodeProps, OracleError>
where
    C: Clock,
{
    let bytes = graph
        .get_node(snapshot, cx_id)
        .map_err(graph_runtime)?
        .ok_or_else(|| OracleError::MechanicNotFound {
            collection: collection.to_string(),
            cx_id,
        })?;
    let props: MechanicsNodeProps =
        serde_json::from_slice(&bytes).map_err(|error| OracleError::MechanicGraphInvalid {
            detail: format!("decode mechanic node {cx_id}: {error}"),
        })?;
    validate_node_props(cx_id, &props)?;
    Ok(props)
}

fn consequence(
    domain: &DomainId,
    props: &MechanicsNodeProps,
    effect: &PendingEffect,
) -> Consequence {
    Consequence {
        action_or_event: format!("{}.{}", props.mechanic_id, effect.field),
        domain: domain.clone(),
        outcome: AnchorValue::Number(effect.delta as f64),
        confidence: effect.confidence,
        hop: effect.hop,
        provenance: pending_ledger_ref(),
    }
}

fn validate_config(config: &MechanicsButterflyConfig) -> Result<(), OracleError> {
    if config.collection.trim().is_empty()
        || config.domain.as_str().trim().is_empty()
        || config.edge_type.trim().is_empty()
        || config.intervention.field.trim().is_empty()
    {
        return Err(OracleError::MechanicGraphInvalid {
            detail: "mechanics consequence requires non-empty collection, domain, edge_type, and intervention field".to_string(),
        });
    }
    if config.max_depth == 0 || config.max_depth > MAX_MECHANICS_DEPTH {
        return Err(OracleError::MechanicGraphInvalid {
            detail: format!("mechanics consequence max_depth must be in 1..={MAX_MECHANICS_DEPTH}"),
        });
    }
    if config.max_edges == 0 {
        return Err(OracleError::MechanicGraphInvalid {
            detail: "mechanics consequence max_edges must be > 0".to_string(),
        });
    }
    if !config.intervention.delta.is_finite() || config.intervention.delta == 0.0 {
        return Err(OracleError::MechanicGraphInvalid {
            detail: "mechanics consequence intervention delta must be finite and non-zero"
                .to_string(),
        });
    }
    if !config.intervention.confidence.is_finite()
        || !(0.0..=1.0).contains(&config.intervention.confidence)
        || config.intervention.confidence == 0.0
    {
        return Err(OracleError::MechanicGraphInvalid {
            detail: "mechanics consequence intervention confidence must be in (0,1]".to_string(),
        });
    }
    Ok(())
}

fn validate_node_props(cx_id: CxId, props: &MechanicsNodeProps) -> Result<(), OracleError> {
    if props.mechanic_id.trim().is_empty()
        || props.kind.trim().is_empty()
        || props.label.trim().is_empty()
    {
        return Err(OracleError::MechanicGraphInvalid {
            detail: format!("mechanic node {cx_id} requires mechanic_id, kind, and label"),
        });
    }
    Ok(())
}

fn validate_influence(edge: &MechanicsInfluenceEdge) -> Result<(), OracleError> {
    if edge.source_field.trim().is_empty()
        || edge.target_field.trim().is_empty()
        || edge.rationale.trim().is_empty()
    {
        return Err(OracleError::MechanicGraphInvalid {
            detail: "mechanic influence requires source_field, target_field, and rationale"
                .to_string(),
        });
    }
    if !edge.multiplier.is_finite()
        || !edge.additive_delta.is_finite()
        || !edge.confidence.is_finite()
        || !(0.0..=1.0).contains(&edge.confidence)
        || edge.confidence == 0.0
    {
        return Err(OracleError::MechanicGraphInvalid {
            detail: "mechanic influence multiplier/additive/confidence are invalid".to_string(),
        });
    }
    Ok(())
}

fn lowered_artifact(
    config: &MechanicsButterflyConfig,
    tree: &ConsequenceTree,
    stats: &MechanicsButterflyStats,
    effects: &[MechanicsEffectTrace],
) -> Value {
    json!({
        "kind": "mechanics_consequence_tree",
        "collection": &config.collection,
        "domain": &config.domain,
        "intervention": &config.intervention,
        "tree": tree,
        "effects": effects,
        "stats": stats,
    })
}

fn ledger_payload(row: &MechanicsButterflyRow) -> Result<Vec<u8>, OracleError> {
    let value = serde_json::to_vec(&json!({
        "mode": "mechanics_butterfly",
        "collection": &row.collection,
        "domain": &row.domain,
        "root_mechanic": row.intervention.root_mechanic,
        "field": &row.intervention.field,
        "effects": row.effects.len(),
        "source_snapshot_seq": row.source_snapshot_seq,
        "written_at_seq": row.written_at_seq,
    }))
    .map_err(codec_error)?;
    RedactionPolicy::check_payload(&value).map_err(|_| OracleError::LedgerWriteFailure)?;
    Ok(value)
}

fn subject_hash(key: &[u8], row: &MechanicsButterflyRow) -> Vec<u8> {
    content_address([
        key,
        row.collection.as_bytes(),
        row.domain.as_str().as_bytes(),
        row.intervention.root_mechanic.as_bytes(),
        row.intervention.field.as_bytes(),
    ])
    .to_vec()
}

fn graph_runtime(error: calyx_core::CalyxError) -> OracleError {
    OracleError::MechanicGraphInvalid {
        detail: format!("{}: {}", error.code, error.message),
    }
}

fn codec_error(error: serde_json::Error) -> OracleError {
    OracleError::ArtifactCodec {
        detail: format!("mechanics consequence JSON codec: {error}"),
    }
}

fn pending_ledger_ref() -> LedgerRef {
    LedgerRef {
        seq: 0,
        hash: [0; 32],
    }
}

fn unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn push_len_prefixed(key: &mut Vec<u8>, value: &[u8]) {
    key.extend_from_slice(&(value.len() as u32).to_be_bytes());
    key.extend_from_slice(value);
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Clone, Debug, PartialEq)]
struct PendingEffect {
    cx_id: CxId,
    field: String,
    delta: f32,
    confidence: f32,
    hop: u8,
}
