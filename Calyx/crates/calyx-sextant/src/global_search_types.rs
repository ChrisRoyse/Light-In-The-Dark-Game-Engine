use std::collections::BTreeMap;

use calyx_core::{CxId, Modality, SlotId, SlotVector};
use serde::{Deserialize, Serialize};

use crate::fusion::{FusionStrategy, RrfProfile};
use crate::global_search_store::GlobalSearchLedgerReadback;
use crate::hit::Hit;
use crate::index::IndexSearchHit;

pub(crate) const DEFAULT_MAX_K: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlobalSearchEntityKind {
    Unit,
    Item,
    Quest,
    Lore,
    Asset,
    Audio,
    Image,
    Code,
    Structured,
}

impl GlobalSearchEntityKind {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Unit => "unit",
            Self::Item => "item",
            Self::Quest => "quest",
            Self::Lore => "lore",
            Self::Asset => "asset",
            Self::Audio => "audio",
            Self::Image => "image",
            Self::Code => "code",
            Self::Structured => "structured",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GlobalSearchSlotSpec {
    Text { slot: SlotId },
    Dense { slot: SlotId, dim: u32 },
}

impl GlobalSearchSlotSpec {
    pub const fn slot(&self) -> SlotId {
        match self {
            Self::Text { slot } | Self::Dense { slot, .. } => *slot,
        }
    }

    pub(crate) const fn dense_dim(&self) -> Option<u32> {
        match self {
            Self::Text { .. } => None,
            Self::Dense { dim, .. } => Some(*dim),
        }
    }

    pub(crate) const fn is_text(&self) -> bool {
        matches!(self, Self::Text { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GlobalSearchConfig {
    pub corpus_id: String,
    pub panel_version: u32,
    pub slots: Vec<GlobalSearchSlotSpec>,
    pub fusion: FusionStrategy,
    #[serde(default)]
    pub slot_weights: BTreeMap<SlotId, f32>,
    pub seed: u64,
    #[serde(default = "default_max_k")]
    pub max_k: usize,
}

impl GlobalSearchConfig {
    pub fn multimodal(corpus_id: impl Into<String>, panel_version: u32) -> Self {
        Self {
            corpus_id: corpus_id.into(),
            panel_version,
            slots: vec![
                GlobalSearchSlotSpec::Text {
                    slot: SlotId::new(8),
                },
                GlobalSearchSlotSpec::Dense {
                    slot: SlotId::new(9),
                    dim: 4,
                },
                GlobalSearchSlotSpec::Dense {
                    slot: SlotId::new(10),
                    dim: 4,
                },
                GlobalSearchSlotSpec::Dense {
                    slot: SlotId::new(11),
                    dim: 4,
                },
            ],
            fusion: FusionStrategy::WeightedRrf {
                profile: RrfProfile::Multimodal,
            },
            slot_weights: BTreeMap::new(),
            seed: 1189,
            max_k: DEFAULT_MAX_K,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GlobalSearchDocument {
    pub document_id: String,
    pub title: String,
    pub body: String,
    pub entity_kind: GlobalSearchEntityKind,
    pub modality: Modality,
    #[serde(default)]
    pub slots: BTreeMap<SlotId, SlotVector>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_uri: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GlobalSearchStoredDocument {
    pub cx_id: CxId,
    pub document_id: String,
    pub title: String,
    pub entity_kind: GlobalSearchEntityKind,
    pub modality: Modality,
    pub indexed_slots: Vec<SlotId>,
    pub search_text: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_uri: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GlobalSearchQuery {
    pub query_id: String,
    pub text: String,
    #[serde(default)]
    pub slots: Vec<SlotId>,
    #[serde(default)]
    pub vectors: BTreeMap<SlotId, SlotVector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example_cx_id: Option<CxId>,
    pub k: usize,
    pub min_score: f32,
    #[serde(default)]
    pub explain: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GlobalSearchReport {
    pub corpus_id: String,
    pub query_id: String,
    pub resolved_slots: Vec<SlotId>,
    pub per_slot_hits: BTreeMap<SlotId, Vec<IndexSearchHit>>,
    pub hits: Vec<Hit>,
    pub hit_documents: Vec<GlobalSearchHitDocument>,
    pub ledger_readback: GlobalSearchLedgerReadback,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GlobalSearchHitDocument {
    pub cx_id: CxId,
    pub document_id: String,
    pub title: String,
    pub entity_kind: GlobalSearchEntityKind,
    pub modality: Modality,
}

fn default_max_k() -> usize {
    DEFAULT_MAX_K
}
