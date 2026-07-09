use calyx_assay::MIN_ASSAY_SAMPLES;
use calyx_core::{SlotId, SlotVector};
use serde_json::json;

use crate::{
    calyx_content::{EngineCalyxContentError, EngineContentKind, store_engine_content_assay},
    calyx_content_tests::{content, fixture_content_store, unique_vault_dir},
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
};

#[test]
fn content_assay_rejects_dense_only_a37_surrogate_when_roster_has_sparse_slot() {
    let vault_dir = unique_vault_dir("assay-sparse-roster");
    let database =
        EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir)).unwrap();
    let store = fixture_content_store(database.clone(), "assay-sparse-roster", 10);
    let mut readbacks = Vec::new();
    let mut labels = Vec::new();
    let sparse_slot = SlotId::new(99);
    for idx in 0..MIN_ASSAY_SAMPLES {
        let positive = idx % 2 == 0;
        let mut record = content(
            EngineContentKind::Story,
            &format!("story-sparse-roster-{idx:02}"),
        );
        record.payload = json!({
            "id": record.id,
            "kind": "story",
            "assay_positive": positive,
            "assay_text": if positive { "radiant archive map clue" } else { "ashen ruin false trail" }
        });
        labels.push(positive);
        let mut readback = store.put_content(&record).unwrap();
        readback
            .measurement
            .measured_slot_ids
            .push(sparse_slot.get());
        readback
            .measurement
            .measured_lens_names
            .push("a38_spladepp_v1_sparse".to_string());
        readback.measurement.measured_learned_lenses += 1;
        readback.constellation.slots.insert(
            sparse_slot,
            SlotVector::Sparse {
                dim: 30_522,
                entries: Vec::new(),
            },
        );
        readbacks.push(readback);
    }

    match store_engine_content_assay(
        &database,
        "issue1479-sparse-roster-surrogate",
        &readbacks,
        &labels,
    ) {
        Err(EngineCalyxContentError::Measurement { phase, reason }) => {
            assert_eq!(phase, "assay");
            assert!(reason.contains("dense-only surrogate"));
            assert!(reason.contains("a38_spladepp_v1_sparse"));
            assert!(reason.contains("exact sparse/multi A37 admission is required"));
        }
        other => panic!("expected dense-only A37 surrogate refusal, got {other:?}"),
    }

    println!(
        "issue1479_dense_only_surrogate_rejected samples={} sparse_slot={} vault={}",
        readbacks.len(),
        sparse_slot.get(),
        vault_dir.display()
    );
}
