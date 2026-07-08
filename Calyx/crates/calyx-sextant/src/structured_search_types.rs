use std::collections::BTreeMap;

use calyx_core::{CxId, Seq, SlotId};
use serde::{Deserialize, Serialize};

use crate::fusion::FusionStrategy;
use crate::hit::Hit;

pub const STRUCTURED_SEARCH_SCHEMA: &str = "calyx.sextant.structured_search.v1";
pub const STRUCTURED_SEARCH_KEY_PREFIX: &[u8] = b"calyx_sextant/structured_search/v1/";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredSearchRequest {
    pub search_id: String,
    pub query_cx_id: CxId,
    pub slots: Vec<SlotId>,
    pub k: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ef: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<Seq>,
    #[serde(default = "default_exclude_query")]
    pub exclude_query: bool,
    #[serde(default)]
    pub explain: bool,
    #[serde(default)]
    pub seed: u64,
}

impl StructuredSearchRequest {
    pub fn new(search_id: impl Into<String>, query_cx_id: CxId, slots: Vec<SlotId>) -> Self {
        Self {
            search_id: search_id.into(),
            query_cx_id,
            slots,
            k: 10,
            ef: None,
            snapshot: None,
            exclude_query: true,
            explain: false,
            seed: 0,
        }
    }

    pub fn with_k(mut self, k: usize) -> Self {
        self.k = k;
        self
    }

    pub fn with_ef(mut self, ef: usize) -> Self {
        self.ef = Some(ef);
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredSearchArtifact {
    pub key_hex: String,
    pub row_preimage_blake3: String,
    pub source_base_rows: usize,
    pub indexed_constellations: usize,
    pub per_slot_indexed_counts: BTreeMap<SlotId, usize>,
    pub per_slot_hit_counts: BTreeMap<SlotId, usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredSearchRow {
    pub schema: String,
    pub search_id: String,
    pub query_cx_id: CxId,
    pub source_snapshot_seq: Seq,
    pub slots: Vec<SlotId>,
    pub k: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ef: Option<usize>,
    pub exclude_query: bool,
    pub fusion: FusionStrategy,
    pub hits: Vec<Hit>,
    pub lowered_artifact: StructuredSearchArtifact,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredSearchRun {
    pub key: Vec<u8>,
    pub key_hex: String,
    pub write_seq: Seq,
    pub row: StructuredSearchRow,
    pub graph_bytes_len: usize,
    pub graph_bytes_blake3: String,
    pub ledger_rows_at_write: usize,
}

fn default_exclude_query() -> bool {
    true
}
