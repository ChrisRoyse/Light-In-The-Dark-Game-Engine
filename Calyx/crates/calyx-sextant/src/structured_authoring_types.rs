use std::collections::BTreeMap;

use calyx_core::{CxId, Seq, SlotId};
use serde::{Deserialize, Serialize};

pub const STRUCTURED_AUTHORING_SCHEMA: &str = "calyx.sextant.structured_authoring_ops.v1";
pub const STRUCTURED_AUTHORING_KEY_PREFIX: &[u8] = b"calyx_sextant/structured_authoring_ops/v1/";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructuredAuthoringOperation {
    Neighbors,
    Define,
    Agree,
    Disagree,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructuredAuthoringStatus {
    Returned,
    NoNeighbors,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredAuthoringRequest {
    pub action_id: String,
    pub operation: StructuredAuthoringOperation,
    pub subject_cx_id: CxId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<SlotId>,
    #[serde(default)]
    pub slot_filter: Vec<SlotId>,
    pub k: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<Seq>,
    #[serde(default)]
    pub explain: bool,
    #[serde(default)]
    pub seed: u64,
}

impl StructuredAuthoringRequest {
    pub fn new(
        action_id: impl Into<String>,
        operation: StructuredAuthoringOperation,
        subject_cx_id: CxId,
    ) -> Self {
        Self {
            action_id: action_id.into(),
            operation,
            subject_cx_id,
            lens: None,
            slot_filter: Vec::new(),
            k: 10,
            snapshot: None,
            explain: false,
            seed: 0,
        }
    }

    pub fn with_lens(mut self, lens: SlotId) -> Self {
        self.lens = Some(lens);
        self
    }

    pub fn with_slot_filter(mut self, slots: Vec<SlotId>) -> Self {
        self.slot_filter = slots;
        self
    }

    pub fn with_k(mut self, k: usize) -> Self {
        self.k = k;
        self
    }

    pub fn at_snapshot(mut self, snapshot: Seq) -> Self {
        self.snapshot = Some(snapshot);
        self
    }

    pub fn with_explain(mut self, explain: bool) -> Self {
        self.explain = explain;
        self
    }

    pub fn with_seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredAuthoringSlotEvidence {
    pub slot: SlotId,
    pub score: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredAuthoringHit {
    pub cx_id: CxId,
    pub rank: usize,
    pub score: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_cosine: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_cosine: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cosine: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spread: Option<f32>,
    pub per_slot: Vec<StructuredAuthoringSlotEvidence>,
    pub provenance_seq: Seq,
    pub provenance_hash_hex: String,
    #[serde(default)]
    pub metadata: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredAuthoringDefinitionSlot {
    pub slot: SlotId,
    pub dimension: usize,
    pub centroid: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredAuthoringDefinition {
    pub subject_cx_id: CxId,
    pub slots: Vec<StructuredAuthoringDefinitionSlot>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredAuthoringArtifact {
    pub key_hex: String,
    pub row_preimage_blake3: String,
    pub source_base_rows: usize,
    pub indexed_constellations: usize,
    pub per_slot_indexed_counts: BTreeMap<SlotId, usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredAuthoringRow {
    pub schema: String,
    pub action_id: String,
    pub operation: StructuredAuthoringOperation,
    pub subject_cx_id: CxId,
    pub source_snapshot_seq: Seq,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<SlotId>,
    #[serde(default)]
    pub slot_filter: Vec<SlotId>,
    pub selected_slots: Vec<SlotId>,
    pub k: usize,
    pub status: StructuredAuthoringStatus,
    pub code: String,
    pub reasons: Vec<String>,
    pub hits: Vec<StructuredAuthoringHit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<StructuredAuthoringDefinition>,
    #[serde(default)]
    pub skipped_insufficient_overlap: Vec<CxId>,
    pub lowered_artifact: StructuredAuthoringArtifact,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredAuthoringRun {
    pub key: Vec<u8>,
    pub key_hex: String,
    pub write_seq: Seq,
    pub row: StructuredAuthoringRow,
    pub graph_bytes_len: usize,
    pub graph_bytes_blake3: String,
    pub ledger_rows_at_write: usize,
}
