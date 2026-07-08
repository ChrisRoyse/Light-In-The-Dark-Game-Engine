use calyx_core::{CxId, Seq};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{ConsequenceTree, DomainId};

pub const MECHANICS_EFFECT_EDGE_TYPE: &str = "mechanic_effect";
pub const MECHANICS_CONSEQUENCE_TREE_KEY_PREFIX: &[u8] = b"oracle-mechanics-butterfly/v1";
pub const MECHANICS_CONSEQUENCE_TREE_SCHEMA: &str = "calyx.oracle.mechanics_butterfly.v1";
pub const MAX_MECHANICS_DEPTH: u8 = crate::DEFAULT_CONSEQUENCE_TREE_MAX_DEPTH;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MechanicsButterflyConfig {
    pub collection: String,
    pub domain: DomainId,
    pub intervention: MechanicsIntervention,
    pub edge_type: String,
    pub max_depth: u8,
    pub max_edges: usize,
}

impl MechanicsButterflyConfig {
    pub fn new(
        collection: impl Into<String>,
        domain: DomainId,
        intervention: MechanicsIntervention,
    ) -> Self {
        Self {
            collection: collection.into(),
            domain,
            intervention,
            edge_type: MECHANICS_EFFECT_EDGE_TYPE.to_string(),
            max_depth: MAX_MECHANICS_DEPTH,
            max_edges: 10_000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MechanicsIntervention {
    pub root_mechanic: CxId,
    pub field: String,
    pub delta: f32,
    pub confidence: f32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MechanicsNodeProps {
    pub mechanic_id: String,
    pub kind: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MechanicsInfluenceEdge {
    pub source_field: String,
    pub target_field: String,
    pub multiplier: f32,
    pub additive_delta: f32,
    pub confidence: f32,
    pub grounded: bool,
    pub rationale: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MechanicsButterflyStats {
    pub nodes_visited: u64,
    pub edges_scanned: u64,
    pub effects_emitted: u64,
    pub field_mismatch_skips: u64,
    pub cycle_skips: u64,
    pub depth_prunes: u64,
    pub threshold_prunes: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MechanicsEffectTrace {
    pub from: CxId,
    pub to: CxId,
    pub from_mechanic: String,
    pub to_mechanic: String,
    pub source_field: String,
    pub target_field: String,
    pub input_delta: f32,
    pub predicted_delta: f32,
    pub multiplier: f32,
    pub additive_delta: f32,
    pub edge_confidence: f32,
    pub confidence: f32,
    pub hop: u8,
    pub rationale: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MechanicsButterflyRow {
    pub schema: String,
    pub issue: u64,
    pub collection: String,
    pub domain: DomainId,
    pub source_snapshot_seq: Seq,
    pub written_at_seq: Seq,
    pub edge_type: String,
    pub max_depth: u8,
    pub max_edges: usize,
    pub hop_attenuation: f32,
    pub min_confidence_threshold: f32,
    pub intervention: MechanicsIntervention,
    pub stats: MechanicsButterflyStats,
    pub tree: ConsequenceTree,
    pub effects: Vec<MechanicsEffectTrace>,
    pub lowered_artifact: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MechanicsButterflyRun {
    pub key: Vec<u8>,
    pub source_snapshot_seq: Seq,
    pub write_seq: Seq,
    pub row: MechanicsButterflyRow,
    pub value_digest_hex: String,
}
