//! Data model for Calyx media ingest (#795): the media index, provenance ledger, and
//! the request/outcome types for `ingest_media`.

use serde::{Deserialize, Serialize};

use crate::tct_cosine::TermCounts;

pub const MEDIA_INDEX_SCHEMA: &str = "litd.calyx.media_index.v1";
pub const MEDIA_LEDGER_SCHEMA: &str = "litd.calyx.media_provenance_ledger.v1";
pub const MEDIA_INGEST_ISSUE: u32 = 795;

/// The kind of finished asset being indexed. Kept coarse: dedup only ever compares
/// entries of the same kind, and search may filter by kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MediaKind {
    Mesh,
    Texture,
    Audio,
    Animation,
    /// A composite, riggable/animated 3D unit (mesh + skin + clips).
    Unit,
}

impl MediaKind {
    pub fn label(self) -> &'static str {
        match self {
            MediaKind::Mesh => "mesh",
            MediaKind::Texture => "texture",
            MediaKind::Audio => "audio",
            MediaKind::Animation => "animation",
            MediaKind::Unit => "unit",
        }
    }
}

/// A request to ingest one finished asset into the Calyx media index.
///
/// `source_relative_path` is a vault-relative path (the real bytes, the source of
/// truth). The ingest reads those bytes and content-addresses them; the caller never
/// supplies the hash. `source_refs` carry provenance (prompt id, upstream issue, tool).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaIngestRequest {
    pub request_id: String,
    pub requested_by: String,
    pub media_id: String,
    pub kind: MediaKind,
    pub source_relative_path: String,
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    pub source_refs: Vec<String>,
}

/// One indexed asset. `content_sha256`/`bytes_on_disk` are read back from the real
/// vault file; `metadata_terms` is the TCT projection used for near-duplicate scoring.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaIndexEntry {
    pub media_id: String,
    pub kind: MediaKind,
    pub content_address: String,
    pub content_sha256: String,
    pub bytes_on_disk: u64,
    pub relative_path: String,
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    pub source_refs: Vec<String>,
    pub metadata_text: String,
    pub metadata_terms: TermCounts,
    pub ingested_seq: u64,
}

/// The full media index (single Aster row, source of truth).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaIndex {
    pub schema: String,
    pub issue: u32,
    pub index_id: String,
    pub source_of_truth: String,
    pub update_count: u64,
    pub entries: Vec<MediaIndexEntry>,
}

/// One provenance ledger record: the audit trail for an ingest decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaProvenanceRecord {
    pub request_id: String,
    pub requested_by: String,
    pub media_id: String,
    pub kind: MediaKind,
    pub content_address: String,
    pub content_sha256: String,
    pub bytes_on_disk: u64,
    pub relative_path: String,
    pub source_refs: Vec<String>,
    pub decision: String,
    pub matched_media_id: Option<String>,
    pub metadata_cosine_milli: u16,
    pub index_sha256: String,
    pub index_bytes: u64,
    pub action_summary: String,
}

/// The full provenance ledger (single Aster row, append-only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaProvenanceLedger {
    pub schema: String,
    pub issue: u32,
    pub ledger_id: String,
    pub source_of_truth: String,
    pub record_count: usize,
    pub records: Vec<MediaProvenanceRecord>,
}

/// The dedup verdict for one ingest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MediaDedupDecision {
    /// Accepted and appended to the index.
    Accepted,
    /// Blocked: the same content bytes are already indexed.
    ExactDuplicate { matched_media_id: String },
    /// Blocked: metadata TCT-cosine to an existing same-kind entry met the threshold.
    NearDuplicate {
        matched_media_id: String,
        cosine_milli: u16,
    },
}

impl MediaDedupDecision {
    pub fn label(&self) -> &'static str {
        match self {
            MediaDedupDecision::Accepted => "accepted",
            MediaDedupDecision::ExactDuplicate { .. } => "exact_duplicate",
            MediaDedupDecision::NearDuplicate { .. } => "near_duplicate",
        }
    }

    pub fn accepted(&self) -> bool {
        matches!(self, MediaDedupDecision::Accepted)
    }

    pub fn matched_media_id(&self) -> Option<&str> {
        match self {
            MediaDedupDecision::Accepted => None,
            MediaDedupDecision::ExactDuplicate { matched_media_id }
            | MediaDedupDecision::NearDuplicate {
                matched_media_id, ..
            } => Some(matched_media_id.as_str()),
        }
    }

    pub fn cosine_milli(&self) -> u16 {
        match self {
            MediaDedupDecision::NearDuplicate { cosine_milli, .. } => *cosine_milli,
            _ => 0,
        }
    }
}

/// The near-duplicate threshold in milli-units. Two same-kind entries whose metadata
/// cosine is `>= tau_milli` are treated as near-duplicates and blocked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaDedupPolicy {
    pub tau_milli: u16,
}

impl Default for MediaDedupPolicy {
    fn default() -> Self {
        Self { tau_milli: 850 }
    }
}

/// A read-back handle over a persisted store row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaStoreReadback<T> {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub value: T,
}

/// The result of one `ingest_media` call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaIngestOutcome {
    pub decision: MediaDedupDecision,
    pub entry: Option<MediaIndexEntry>,
    pub index: MediaStoreReadback<MediaIndex>,
    pub ledger: MediaStoreReadback<MediaProvenanceLedger>,
}

/// One search hit: an indexed media id and its TCT-cosine score against the query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaSearchHit {
    pub media_id: String,
    pub kind: MediaKind,
    pub content_address: String,
    pub cosine_milli: u16,
}
