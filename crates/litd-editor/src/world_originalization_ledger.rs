//! Closed-schema source of truth for Ashen Reach world-name originalization (#1670).
//!
//! Stable identity is deliberately separate from player-facing names. Renaming a slug,
//! display name, or lore blurb must never change the ledger or source graph identifiers.

use serde::{Deserialize, Serialize};

pub const WORLD_ORIGINALIZATION_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorldOriginalizationEntityKind {
    Area,
    Region,
    Road,
    World,
}

/// Lifecycle state of a stable identity in one ledger generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorldOriginalizationEntryStatus {
    /// The source node exists in the current graph and has player-facing canon.
    Active,
    /// The source node was removed; its identity is retained and must never be reused.
    Tombstone,
}

/// One complete, generation-stamped mapping of source graph nodes to Ashen Reach canon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldOriginalizationLedger {
    pub schema_version: u32,
    /// Stable opaque ledger identity (`worl_` plus 32 lowercase hexadecimal digits).
    pub ledger_id: String,
    /// Monotonic persisted revision. Zero is not a valid committed generation.
    pub generation: u64,
    /// SHA-256 of the exact, ordered source-node inventory used for validation.
    pub source_inventory_fingerprint: String,
    pub entries: Vec<WorldOriginalizationEntry>,
}

/// Originalized canon for exactly one stable source graph node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldOriginalizationEntry {
    /// Stable opaque row identity (`wore_` plus 32 lowercase hexadecimal digits).
    pub entry_id: String,
    /// Explicit lifecycle state; omitted/default status is forbidden by the closed schema.
    pub status: WorldOriginalizationEntryStatus,
    /// Closed entity classification; must agree with `source_node_id`'s namespace.
    pub entity_kind: WorldOriginalizationEntityKind,
    /// Exact stable identifier from the factual source world graph.
    pub source_node_id: String,
    /// Player-facing URL/data slug; mutable canon, never an identity key.
    pub canonical_slug: String,
    /// Player-facing Ashen Reach name; mutable canon, never an identity key.
    pub display_name: String,
    /// Original Ashen Reach lore blurb; source mechanics/topology do not belong here.
    pub lore: String,
}
