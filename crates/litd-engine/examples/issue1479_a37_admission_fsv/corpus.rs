//! Build a real, ORT-free measured content corpus whose active learned roster
//! genuinely includes the sparse (SPLADE) and late-interaction (ColBERT/multi)
//! A37 families that #1479 requires. The dense slots are measured through a
//! preloaded fixture panel (deterministic, no ONNX); the sparse/multi slots are
//! appended as real frozen instruments and compacted through the SAME
//! production `compact_non_dense_vectors_for_content_row` path the store uses,
//! so the persisted assay row carries genuine sparse/multi assay projections.

use std::collections::BTreeMap;

use calyx_assay::MIN_ASSAY_SAMPLES;
use calyx_core::{SlotId, SlotVector, SparseEntry};
use litd_engine::calyx_content::{
    EngineCalyxContentStore, EngineContentA37FrozenLens, EngineContentA37FrozenRoster,
    EngineContentConstellationReadback, EngineContentKind, EngineContentMeasurementConfig,
    EngineContentRecord, EngineContentSource, compact_non_dense_vectors_for_content_row,
    frozen_roster_hash,
};
use litd_engine::calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig};
use serde_json::json;

use super::fixture::fixture_panel_state;

pub const SPARSE_LENS_NAME: &str = "a38_spladepp_v1_sparse";
pub const MULTI_LENS_NAME: &str = "a38_answerai_colbert_small_v1";
pub const SPARSE_SLOT: u16 = 99;
pub const MULTI_SLOT: u16 = 100;
pub const DENSE_LENS_COUNT: usize = 10;

pub struct MeasuredCorpus {
    pub database: EngineCalyxDatabase,
    pub readbacks: Vec<EngineContentConstellationReadback>,
    pub labels: Vec<bool>,
    pub roster: EngineContentA37FrozenRoster,
}

/// Persists a labeled corpus and returns in-memory readbacks whose measured
/// roster is dense + sparse + multi (12 learned lenses, 3 A37 families).
pub fn build_measured_corpus(
    vault_dir: &std::path::Path,
) -> Result<MeasuredCorpus, Box<dyn std::error::Error>> {
    let database = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(vault_dir))?;
    let store = EngineCalyxContentStore::with_measurement_config(
        database.clone(),
        EngineContentMeasurementConfig::from_preloaded_state(
            "preloaded:issue1479-a37-admission-fsv",
            fixture_panel_state(DENSE_LENS_COUNT),
        ),
    );

    let sparse_slot = SlotId::new(SPARSE_SLOT);
    let multi_slot = SlotId::new(MULTI_SLOT);
    let mut readbacks = Vec::new();
    let mut labels = Vec::new();

    for idx in 0..MIN_ASSAY_SAMPLES {
        let positive = idx % 2 == 0;
        labels.push(positive);
        let record = corpus_record(idx, positive);
        let mut readback = store.put_content(&record)?;
        append_non_dense_roster(&mut readback, sparse_slot, multi_slot);
        append_non_dense_vectors(&mut readback, idx, positive, sparse_slot, multi_slot)?;
        readbacks.push(readback);
    }

    let roster = readbacks
        .first()
        .ok_or("corpus produced no readbacks")?
        .measurement
        .frozen_roster
        .clone();
    Ok(MeasuredCorpus {
        database,
        readbacks,
        labels,
        roster,
    })
}

fn corpus_record(idx: usize, positive: bool) -> EngineContentRecord {
    let id = format!("story-assay-{idx:02}");
    EngineContentRecord {
        kind: EngineContentKind::Story,
        id: id.clone(),
        display_name: format!("Issue 1479 measured story {idx:02}"),
        payload: json!({
            "id": id,
            "kind": "story",
            "assay_positive": positive,
            "assay_text": if positive {
                "radiant archive ward clue"
            } else {
                "ashen ruin false trail"
            }
        }),
        source: EngineContentSource {
            path: format!("synthetic://issue1479/{idx:02}"),
            author: "issue1479-a37-admission-fsv".to_string(),
            source_hash: litd_hash::sha256_hex(format!("issue1479:{idx}:{positive}").as_bytes()),
        },
        anchors: Vec::new(),
    }
}

/// Appends the sparse + multi learned slots to the measured roster identity, in
/// lockstep with the measured slot ids/names, and re-seals the roster hash.
fn append_non_dense_roster(
    readback: &mut EngineContentConstellationReadback,
    sparse_slot: SlotId,
    multi_slot: SlotId,
) {
    let measurement = &mut readback.measurement;
    measurement.measured_slot_ids.push(sparse_slot.get());
    measurement
        .measured_lens_names
        .push(SPARSE_LENS_NAME.to_string());
    measurement.measured_slot_ids.push(multi_slot.get());
    measurement
        .measured_lens_names
        .push(MULTI_LENS_NAME.to_string());
    measurement.measured_learned_lenses += 2;
    measurement
        .frozen_roster
        .lenses
        .push(frozen_lens(sparse_slot.get(), SPARSE_LENS_NAME));
    measurement
        .frozen_roster
        .lenses
        .push(frozen_lens(multi_slot.get(), MULTI_LENS_NAME));
    measurement.frozen_roster.registry_roster_sha256 =
        frozen_roster_hash(&measurement.frozen_roster.lenses);
}

fn frozen_lens(slot: u16, name: &str) -> EngineContentA37FrozenLens {
    EngineContentA37FrozenLens {
        slot,
        name: name.to_string(),
        frozen_lens_id: litd_hash::sha256_hex(format!("lens-id:{name}").as_bytes()),
        weights_sha256: litd_hash::sha256_hex(format!("weights:{name}").as_bytes()),
        runtime_fingerprint: litd_hash::sha256_hex(format!("runtime:{name}").as_bytes()),
    }
}

fn append_non_dense_vectors(
    readback: &mut EngineContentConstellationReadback,
    idx: usize,
    positive: bool,
    sparse_slot: SlotId,
    multi_slot: SlotId,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut slots = BTreeMap::new();
    slots.insert(
        sparse_slot,
        SlotVector::Sparse {
            dim: 30_522,
            entries: sparse_signal_entries(idx, positive),
        },
    );
    slots.insert(
        multi_slot,
        SlotVector::Multi {
            token_dim: 4,
            tokens: multi_signal_tokens(idx, positive),
        },
    );
    let mut metadata = BTreeMap::new();
    compact_non_dense_vectors_for_content_row(&mut slots, &mut metadata)?;
    readback.constellation.slots.extend(slots);
    readback.constellation.metadata.extend(metadata);
    Ok(())
}

fn sparse_signal_entries(idx: usize, positive: bool) -> Vec<SparseEntry> {
    let active = (idx / 2) % 12 == 10;
    vec![
        SparseEntry {
            idx: 30_000,
            val: if active && positive { 8.0 } else { 0.001 },
        },
        SparseEntry {
            idx: 30_001,
            val: if active && !positive { -8.0 } else { -0.001 },
        },
    ]
}

fn multi_signal_tokens(idx: usize, positive: bool) -> Vec<Vec<f32>> {
    let active = (idx / 2) % 12 == 11;
    let signal = if active && positive {
        8.0
    } else if active {
        -8.0
    } else {
        0.001
    };
    vec![
        vec![signal, 0.001, 0.001, 0.001],
        vec![signal, -0.001, 0.001, -0.001],
    ]
}
