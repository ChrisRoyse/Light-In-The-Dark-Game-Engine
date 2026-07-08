use std::fs;
use std::path::Path;

use calyx_assay::{
    AssayStore, AssaySubject, EstimatorKind, IISign, StructuredInteractionInformationTriple,
    materialize_structured_interaction_information,
};
use serde_json::json;

mod issue1396_interaction_information_support;
use issue1396_interaction_information_support::*;

#[test]
fn issue1396_structured_interaction_information_fsv() {
    let root = fsv_root();
    reset_issue1396_path(&root);
    fs::create_dir_all(&root).expect("create issue1396 fsv root");

    let redundant = redundant_happy_path(&root.join("happy-redundant"));
    let synergy = synergy_happy_path(&root.join("happy-synergy"));
    let duplicate_slots = edge_duplicate_slots_preserves_state(&root.join("edge-duplicate-slots"));
    let missing_slots = edge_missing_slots_preserves_state(&root.join("edge-missing-slots"));
    let too_many_rows = edge_too_many_rows_preserves_state(&root.join("edge-too-many-rows"));
    let absent_slot = edge_absent_slot_preserves_state(&root.join("edge-absent-slot"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Aster Base CF structured rows and Slot CF dense field rows feed interaction information; Aster Assay CF SlotTriple row and Ledger CF row are reloaded and decoded after commit",
        "happy": {
            "redundant": redundant,
            "synergy": synergy,
        },
        "edges": {
            "duplicate_slots_preserves_state": duplicate_slots,
            "missing_slots_preserves_state": missing_slots,
            "too_many_rows_preserves_state": too_many_rows,
            "absent_slot_preserves_state": absent_slot,
        },
    });
    let readback_path = root.join("issue1396-interaction-information-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).expect("serialize issue1396 readback"),
    )
    .expect("write issue1396 readback");

    println!("ISSUE1396_FSV_ROOT={}", root.display());
    println!("ISSUE1396_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());

    assert_eq!(readback["happy"]["redundant"]["after"]["assay_rows"], 1);
    assert_eq!(
        readback["happy"]["redundant"]["after"]["ledger_rows"],
        readback["happy"]["redundant"]["before"]["ledger_rows"]
            .as_u64()
            .unwrap()
            + 1
    );
    assert_eq!(readback["happy"]["redundant"]["run"]["persisted_rows"], 1);
    assert_eq!(
        readback["happy"]["redundant"]["run"]["source_rows"],
        SAMPLE_COUNT
    );
    assert_eq!(
        readback["happy"]["redundant"]["run"]["result"]["sign"],
        "Redundant"
    );
    assert!(
        readback["happy"]["redundant"]["run"]["result"]["ii"]
            .as_f64()
            .unwrap()
            > 0.0
    );
    assert_eq!(
        readback["happy"]["redundant"]["assay_row"]["decoded"]["estimate"]["estimator"],
        "interaction_information"
    );
    assert_eq!(
        readback["happy"]["redundant"]["assay_row"]["decoded"]["subject"]["slot_triple"]["a"],
        SLOT_DAMAGE.get()
    );
    assert_eq!(
        readback["happy"]["redundant"]["ii_payload_matches_run"],
        true
    );
    assert_eq!(readback["happy"]["synergy"]["after"]["assay_rows"], 1);
    assert_eq!(
        readback["happy"]["synergy"]["run"]["source_rows"],
        SYNERGY_SAMPLE_COUNT
    );
    assert_eq!(
        readback["happy"]["synergy"]["run"]["result"]["sign"],
        "Synergistic"
    );
    assert!(
        readback["happy"]["synergy"]["run"]["result"]["ii"]
            .as_f64()
            .unwrap()
            < 0.0
    );
    assert_eq!(readback["happy"]["synergy"]["ii_payload_matches_run"], true);
    assert_edge_preserved(
        &readback["edges"]["duplicate_slots_preserves_state"],
        "CALYX_II_INVALID_CONFIG",
    );
    assert_edge_preserved(
        &readback["edges"]["missing_slots_preserves_state"],
        "CALYX_ASSAY_INSUFFICIENT_SAMPLES",
    );
    assert_edge_preserved(
        &readback["edges"]["too_many_rows_preserves_state"],
        "CALYX_II_INVALID_CONFIG",
    );
    assert_edge_preserved(
        &readback["edges"]["absent_slot_preserves_state"],
        "CALYX_II_INVALID_CONFIG",
    );
}

fn redundant_happy_path(root: &Path) -> serde_json::Value {
    let vault = prepared_vault(root, SAMPLE_COUNT, SlotMode::Dense);
    let before = aggregate_state(&vault);
    let run = materialize_structured_interaction_information(&vault, triple(), config())
        .expect("materialize interaction information");
    let after = aggregate_state(&vault);
    let loaded = AssayStore::load_from_vault(&vault).expect("load assay rows");
    let subject = AssaySubject::SlotTriple {
        a: SLOT_DAMAGE,
        b: SLOT_THREAT,
        c: SLOT_HEAT,
    };
    let row = loaded
        .get(&run.cache_key, &subject)
        .expect("loaded II row")
        .clone();
    let raw_row = raw_assay_row(&vault, run.write_seq, &row);
    let payload_result: calyx_assay::IIResult =
        serde_json::from_value(row.payload.as_ref().unwrap()["interaction_information"].clone())
            .unwrap();
    let source_proof = source_proof(&vault, &[0, 1, SAMPLE_COUNT - 1]);

    assert_eq!(run.result.sign, IISign::Redundant);
    assert_eq!(
        row.estimate.estimator,
        EstimatorKind::InteractionInformation
    );

    json!({
        "before": before,
        "after": after,
        "run": run,
        "assay_row": raw_row,
        "ii_payload_matches_run": payload_result == run.result,
        "source_proof": source_proof,
    })
}

fn synergy_happy_path(root: &Path) -> serde_json::Value {
    let vault = prepared_synergy_vault(root, SYNERGY_SAMPLE_COUNT);
    let before = aggregate_state(&vault);
    let run =
        materialize_structured_interaction_information(&vault, synergy_triple(), synergy_config())
            .expect("materialize synergistic interaction information");
    let after = aggregate_state(&vault);
    let loaded = AssayStore::load_from_vault(&vault).expect("load synergy assay rows");
    let subject = AssaySubject::SlotTriple {
        a: SLOT_LOAD,
        b: SLOT_COOLDOWN,
        c: SLOT_COMBO,
    };
    let row = loaded
        .get(&run.cache_key, &subject)
        .expect("loaded synergy II row")
        .clone();
    let raw_row = raw_assay_row(&vault, run.write_seq, &row);
    let payload_result: calyx_assay::IIResult =
        serde_json::from_value(row.payload.as_ref().unwrap()["interaction_information"].clone())
            .unwrap();

    assert_eq!(run.result.sign, IISign::Synergistic);
    assert_eq!(
        row.estimate.estimator,
        EstimatorKind::InteractionInformation
    );

    json!({
        "before": before,
        "after": after,
        "run": run,
        "assay_row": raw_row,
        "ii_payload_matches_run": payload_result == run.result,
        "source_proof": source_proof_for_slots(
            &vault,
            &[0, 1, SYNERGY_SAMPLE_COUNT - 1],
            [SLOT_LOAD, SLOT_COOLDOWN, SLOT_COMBO],
        ),
    })
}

fn edge_duplicate_slots_preserves_state(root: &Path) -> serde_json::Value {
    let vault = prepared_vault(root, SAMPLE_COUNT, SlotMode::Dense);
    let before = aggregate_state(&vault);
    let error = materialize_structured_interaction_information(
        &vault,
        StructuredInteractionInformationTriple {
            label: "bad_duplicate".to_string(),
            slot_a: SLOT_DAMAGE,
            slot_b: SLOT_DAMAGE,
            slot_c: SLOT_HEAT,
        },
        config(),
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_missing_slots_preserves_state(root: &Path) -> serde_json::Value {
    let vault = prepared_vault(root, SAMPLE_COUNT, SlotMode::MissingHeat);
    let before = aggregate_state(&vault);
    let error =
        materialize_structured_interaction_information(&vault, triple(), config()).unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_too_many_rows_preserves_state(root: &Path) -> serde_json::Value {
    let vault = prepared_vault(root, SAMPLE_COUNT, SlotMode::Dense);
    let before = aggregate_state(&vault);
    let mut bad_config = config();
    bad_config.max_rows = 10;
    let error =
        materialize_structured_interaction_information(&vault, triple(), bad_config).unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_absent_slot_preserves_state(root: &Path) -> serde_json::Value {
    let vault = prepared_vault(root, SAMPLE_COUNT, SlotMode::AbsentHeat);
    let before = aggregate_state(&vault);
    let error =
        materialize_structured_interaction_information(&vault, triple(), config()).unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}
