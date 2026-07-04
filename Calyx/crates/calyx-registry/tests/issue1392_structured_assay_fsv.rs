use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_assay::AssayStore;
use calyx_aster::cf::{ColumnFamily, base_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    AnchorKind, FixedClock, Panel, SlotState, StructuredRecord, StructuredValue, VaultId,
};
use calyx_registry::{
    CapabilityGatePolicy, CapabilityGateThresholds, IngestMicrobatchController,
    StructuredPanelAssayConfig, SwapController, apply_structured_panel_assay_gates,
    game_unit_default, ingest_structured_records, load_vault_panel_state,
    materialize_panel_template, persist_vault_panel_state,
};
use serde_json::json;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const ISSUE: u64 = 1_392;
const CREATED_AT: u64 = 1_392_000;
const SAMPLE_COUNT: usize = 64;

#[test]
fn issue1392_structured_assay_bits_gate_fsv() {
    let root = fsv_root();
    reset_issue1392_path(&root);
    fs::create_dir_all(&root).expect("create issue1392 fsv root");

    let happy = happy_path(&root.join("happy"));
    let missing_anchor = edge_missing_anchor_preserves_state(&root.join("edge-missing-anchor"));
    let insufficient =
        edge_insufficient_grounded_samples_preserves_state(&root.join("edge-insufficient"));
    let mixed_outcome = edge_mixed_outcome_types_preserve_state(&root.join("edge-mixed-outcome"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "durable Aster Base CF rows and Slot CF rows feed KSG; durable Aster Assay CF rows are reloaded before gating; persisted vault panel state is loaded after lifecycle transitions",
        "happy": happy,
        "edges": {
            "missing_anchor_preserves_state": missing_anchor,
            "insufficient_grounded_samples_preserves_state": insufficient,
            "mixed_outcome_types_preserve_state": mixed_outcome,
        },
    });
    let readback_path = root.join("issue1392-structured-assay-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).expect("serialize readback"),
    )
    .expect("write issue1392 readback");

    assert_eq!(readback["happy"]["input_count"], SAMPLE_COUNT);
    assert_eq!(readback["happy"]["before"]["base_rows"], SAMPLE_COUNT);
    assert_eq!(
        readback["happy"]["after"]["assay"]["cf_rows"],
        readback["happy"]["non_retired_slot_count"]
    );
    assert_eq!(
        readback["happy"]["after"]["assay"]["loaded_store_rows"],
        readback["happy"]["non_retired_slot_count"]
    );
    assert!(
        readback["happy"]["run"]["decision_counts"]["admit"]
            .as_u64()
            .unwrap()
            >= 1
    );
    assert!(
        readback["happy"]["run"]["decision_counts"]["park"]
            .as_u64()
            .unwrap()
            >= 1
    );
    assert!(
        readback["happy"]["run"]["decision_counts"]["retire"]
            .as_u64()
            .unwrap()
            >= 1
    );
    assert!(
        readback["happy"]["run"]["evaluations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|evaluation| evaluation["decision"] == "park"
                && evaluation["reason"]
                    .as_str()
                    .unwrap()
                    .contains("below 0.0500"))
    );
    assert!(
        readback["happy"]["run"]["evaluations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|evaluation| evaluation["decision"] == "retire"
                && evaluation["max_pairwise_corr"].as_f64().unwrap() > 0.6)
    );
    assert_edge_preserved(&readback["edges"]["missing_anchor_preserves_state"]);
    assert_edge_preserved(&readback["edges"]["insufficient_grounded_samples_preserves_state"]);
    assert_edge_preserved(&readback["edges"]["mixed_outcome_types_preserve_state"]);
    assert_eq!(
        readback["edges"]["missing_anchor_preserves_state"]["error_code"],
        "CALYX_ASSAY_INSUFFICIENT_SAMPLES"
    );
    assert_eq!(
        readback["edges"]["insufficient_grounded_samples_preserves_state"]["error_code"],
        "CALYX_ASSAY_INSUFFICIENT_SAMPLES"
    );
    assert_eq!(
        readback["edges"]["mixed_outcome_types_preserve_state"]["error_code"],
        "CALYX_RECORD_SCHEMA_VIOLATION"
    );

    println!("ISSUE1392_FSV_ROOT={}", root.display());
    println!("ISSUE1392_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());
}

fn happy_path(root: &Path) -> serde_json::Value {
    reset_issue1392_path(root);
    fs::create_dir_all(root).expect("create happy root");
    let vault_dir = root.join("vault");
    let (vault, panel, registry) = materialized_unit_vault(&vault_dir);
    persist_vault_panel_state(&vault_dir, &panel, &registry).expect("persist initial panel");
    let loaded_before = load_vault_panel_state(&vault_dir).expect("load initial panel");
    let records = unit_records_with_reward_anchor(SAMPLE_COUNT);
    let commit = ingest_structured_records(
        &vault,
        &loaded_before.panel,
        &loaded_before.registry,
        &records,
        &IngestMicrobatchController::default(),
        CREATED_AT + 10,
    )
    .expect("ingest grounded assay records");
    assert_eq!(commit.input_count, SAMPLE_COUNT);
    let before = state_readback(&vault, &loaded_before.panel, &AssayStore::default());

    let mut controller = SwapController::new(loaded_before.panel.clone());
    let run = apply_structured_panel_assay_gates(
        &vault,
        &mut controller,
        &loaded_before.registry,
        StructuredPanelAssayConfig {
            anchor: AnchorKind::Reward,
            corpus_shard: "issue1392-game-unit-balance".to_string(),
            k: 3,
            thresholds: CapabilityGateThresholds::default(),
            policy: CapabilityGatePolicy::structured_game_panel(),
        },
        CREATED_AT + 20,
    )
    .expect("apply structured assay gate");
    persist_vault_panel_state(&vault_dir, controller.panel(), &loaded_before.registry)
        .expect("persist gated panel");
    let loaded_after = load_vault_panel_state(&vault_dir).expect("load gated panel");
    let loaded_assay = AssayStore::load_from_vault(&vault).expect("load assay rows");
    let after = state_readback(&vault, &loaded_after.panel, &loaded_assay);
    let base_row_proof = base_row_proof(&vault, &commit.ids);
    let assay_row_proof = assay_row_proof(&vault, &loaded_assay);

    json!({
        "input_count": records.len(),
        "commit_ids": commit.ids.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "panel_version": loaded_before.panel.version,
        "non_retired_slot_count": loaded_before.panel.slots.iter().filter(|slot| slot.state != SlotState::Retired).count(),
        "content_slot_count": loaded_before.panel.slots.iter().filter(|slot| slot.state != SlotState::Retired && !slot.retrieval_only).count(),
        "before": before,
        "after": after,
        "run": run_json(&run),
        "base_row_proof": base_row_proof,
        "assay_row_proof": assay_row_proof,
    })
}

fn edge_missing_anchor_preserves_state(root: &Path) -> serde_json::Value {
    run_edge_case(
        root,
        unit_records_without_anchor(SAMPLE_COUNT),
        AnchorKind::Reward,
        SAMPLE_COUNT,
    )
}

fn edge_insufficient_grounded_samples_preserves_state(root: &Path) -> serde_json::Value {
    run_edge_case(
        root,
        unit_records_with_reward_anchor(49),
        AnchorKind::Reward,
        49,
    )
}

fn edge_mixed_outcome_types_preserve_state(root: &Path) -> serde_json::Value {
    run_edge_case(
        root,
        unit_records_with_mixed_reward_anchor(SAMPLE_COUNT),
        AnchorKind::Reward,
        SAMPLE_COUNT,
    )
}

fn run_edge_case(
    root: &Path,
    records: Vec<StructuredRecord>,
    anchor: AnchorKind,
    expected_inputs: usize,
) -> serde_json::Value {
    reset_issue1392_path(root);
    fs::create_dir_all(root).expect("create edge root");
    let vault_dir = root.join("vault");
    let (vault, panel, registry) = materialized_unit_vault(&vault_dir);
    persist_vault_panel_state(&vault_dir, &panel, &registry).expect("persist initial edge panel");
    let loaded_before = load_vault_panel_state(&vault_dir).expect("load edge panel");
    let commit = ingest_structured_records(
        &vault,
        &loaded_before.panel,
        &loaded_before.registry,
        &records,
        &IngestMicrobatchController::default(),
        CREATED_AT + 30,
    )
    .expect("edge ingest should succeed before assay validation");
    assert_eq!(commit.input_count, expected_inputs);
    let before_assay = AssayStore::load_from_vault(&vault).expect("load empty assay");
    let before = state_readback(&vault, &loaded_before.panel, &before_assay);

    let mut controller = SwapController::new(loaded_before.panel.clone());
    let error = apply_structured_panel_assay_gates(
        &vault,
        &mut controller,
        &loaded_before.registry,
        StructuredPanelAssayConfig {
            anchor,
            corpus_shard: "issue1392-edge".to_string(),
            k: 3,
            thresholds: CapabilityGateThresholds::default(),
            policy: CapabilityGatePolicy::structured_game_panel(),
        },
        CREATED_AT + 40,
    )
    .unwrap_err();
    persist_vault_panel_state(&vault_dir, controller.panel(), &loaded_before.registry)
        .expect("persist unchanged edge panel");
    let loaded_after = load_vault_panel_state(&vault_dir).expect("load unchanged edge panel");
    let after_assay = AssayStore::load_from_vault(&vault).expect("reload edge assay");
    let after = state_readback(&vault, &loaded_after.panel, &after_assay);

    json!({
        "input_count": expected_inputs,
        "before": before,
        "after": after,
        "error_code": error.code,
        "error_message": error.message,
        "error_remediation": error.remediation,
    })
}

fn run_json(run: &calyx_registry::StructuredPanelAssayGateRun) -> serde_json::Value {
    json!({
        "cache_key": &run.cache_key,
        "source_snapshot_seq": run.source_snapshot_seq,
        "assay_write_seq": run.assay_write_seq,
        "sample_count": run.sample_count,
        "outcome_summary": &run.outcome_summary,
        "persisted_rows": run.persisted_rows,
        "panel_version": run.panel_version,
        "decision_counts": run.decision_counts,
        "lens_rows": run.lens_rows.iter().map(|row| json!({
            "slot_id": row.slot_id.to_string(),
            "slot_key": row.slot_key,
            "lens_id": row.lens_id.to_string(),
            "bits": row.estimate.bits,
            "ci_low": row.estimate.ci_low,
            "ci_high": row.estimate.ci_high,
            "n_samples": row.estimate.n_samples,
            "estimator": row.estimate.estimator,
            "trust": row.estimate.trust,
            "max_pairwise_corr": row.max_pairwise_corr,
        })).collect::<Vec<_>>(),
        "evaluations": run.evaluations.iter().map(|evaluation| json!({
            "lens_id": evaluation.lens_id.to_string(),
            "decision": evaluation.decision,
            "signal_bits": evaluation.signal_bits,
            "signal_grounded": evaluation.signal_grounded,
            "max_pairwise_corr": evaluation.max_pairwise_corr,
            "signal_kind": evaluation.card.signal_kind.as_str(),
            "reason": evaluation.reason,
        })).collect::<Vec<_>>(),
        "outcomes": run.outcomes.iter().map(|outcome| json!({
            "slot_id": outcome.slot_id.to_string(),
            "lens_id": outcome.lens_id.to_string(),
            "decision": outcome.decision,
            "state": format!("{:?}", outcome.state),
            "reason": outcome.reason,
        })).collect::<Vec<_>>(),
    })
}

fn state_readback(
    vault: &AsterVault<FixedClock>,
    panel: &Panel,
    assay: &AssayStore,
) -> serde_json::Value {
    let snapshot = vault.latest_seq();
    let assay_rows = assay.rows();
    json!({
        "latest_seq": snapshot,
        "base_rows": vault.scan_cf_at(snapshot, ColumnFamily::Base).expect("scan base").len(),
        "ledger_rows": vault.scan_cf_at(snapshot, ColumnFamily::Ledger).expect("scan ledger").len(),
        "assay": {
            "cf_rows": vault.scan_cf_at(snapshot, ColumnFamily::Assay).expect("scan assay").len(),
            "loaded_store_rows": assay_rows.len(),
            "loaded_rows": assay_rows.iter().map(|row| json!({
                "subject": format!("{:?}", row.subject),
                "anchor": row.cache_key.anchor.grounding_key(),
                "bits": row.estimate.bits,
                "ci_low": row.estimate.ci_low,
                "ci_high": row.estimate.ci_high,
                "n_samples": row.estimate.n_samples,
                "estimator": row.estimate.estimator,
                "trust": row.estimate.trust,
                "payload": row.payload,
            })).collect::<Vec<_>>(),
        },
        "state_counts": state_counts(panel),
        "slot_states": panel.slots.iter().map(|slot| json!({
            "slot_id": slot.slot_id.to_string(),
            "slot_key": slot.slot_key.key(),
            "state": format!("{:?}", slot.state),
            "retrieval_only": slot.retrieval_only,
        })).collect::<Vec<_>>(),
    })
}

fn state_counts(panel: &Panel) -> serde_json::Value {
    json!({
        "total": panel.slots.len(),
        "active": panel.slots.iter().filter(|slot| slot.state == SlotState::Active).count(),
        "parked": panel.slots.iter().filter(|slot| slot.state == SlotState::Parked).count(),
        "retired": panel.slots.iter().filter(|slot| slot.state == SlotState::Retired).count(),
        "panel_version": panel.version,
    })
}

fn base_row_proof(
    vault: &AsterVault<FixedClock>,
    ids: &[calyx_core::CxId],
) -> Vec<serde_json::Value> {
    let snapshot = vault.latest_seq();
    ids.iter()
        .take(5)
        .map(|id| {
            let bytes = vault
                .read_cf_at(snapshot, ColumnFamily::Base, &base_key(*id))
                .expect("read base")
                .expect("base row exists");
            let decoded = encode::decode_constellation_base(&bytes).expect("decode base");
            json!({
                "cx_id": id.to_string(),
                "base_cf_value_blake3": blake3::hash(&bytes).to_hex().to_string(),
                "anchor_count": decoded.anchors.len(),
                "anchor_kinds": decoded.anchors.iter().map(|anchor| anchor.kind.grounding_key()).collect::<Vec<_>>(),
                "metadata_anchor_count": decoded.metadata.get("structured.anchor_count").cloned(),
            })
        })
        .collect()
}

fn assay_row_proof(
    vault: &AsterVault<FixedClock>,
    loaded_assay: &AssayStore,
) -> Vec<serde_json::Value> {
    let snapshot = vault.latest_seq();
    let raw_rows = vault
        .scan_cf_at(snapshot, ColumnFamily::Assay)
        .expect("scan assay rows");
    assert_eq!(raw_rows.len(), loaded_assay.rows().len());
    raw_rows
        .into_iter()
        .map(|(key, value)| {
            let decoded: serde_json::Value =
                serde_json::from_slice(&value).expect("decode assay row json");
            json!({
                "key_blake3": blake3::hash(&key).to_hex().to_string(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value_len": value.len(),
                "decoded": decoded,
            })
        })
        .collect()
}

fn assert_edge_preserved(edge: &serde_json::Value) {
    assert_eq!(edge["before"]["assay"], edge["after"]["assay"]);
    assert_eq!(
        edge["before"]["state_counts"],
        edge["after"]["state_counts"]
    );
    assert_eq!(edge["before"]["slot_states"], edge["after"]["slot_states"]);
}

fn materialized_unit_vault(
    vault_dir: &Path,
) -> (AsterVault<FixedClock>, Panel, calyx_registry::Registry) {
    reset_issue1392_path(vault_dir);
    let materialized = materialize_panel_template(&game_unit_default(), CREATED_AT)
        .expect("materialize game unit panel");
    assert!(materialized.inactive_unmaterialized_slots.is_empty());
    let mut controller = SwapController::new(materialized.panel);
    let reference_slots = controller
        .panel()
        .slots
        .iter()
        .filter(|slot| {
            slot.slot_key.key().ends_with(".reference_hash")
                || matches!(
                    slot.slot_key.key(),
                    "game_unit.unit_type.categorical_one_hot"
                        | "game_unit.stat_vector.record_vector"
                )
        })
        .map(|slot| slot.slot_id)
        .collect::<Vec<_>>();
    for slot in reference_slots {
        controller
            .retire_lens(slot, CREATED_AT + 1)
            .expect("retire high-dim hash slot for FSV runtime");
    }
    let panel = controller.panel().clone();
    assert!(
        panel
            .slots
            .iter()
            .filter(|slot| slot.state != SlotState::Retired && !slot.retrieval_only)
            .count()
            >= 10
    );
    let vault = AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue1392-structured-assay".to_vec(),
        VaultOptions {
            panel: Some(panel.clone()),
            ..VaultOptions::default()
        },
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1392 vault");
    (vault, panel, materialized.registry)
}

fn unit_records_with_reward_anchor(count: usize) -> Vec<StructuredRecord> {
    (0..count)
        .map(|index| unit_record(index, true, None))
        .collect()
}

fn unit_records_without_anchor(count: usize) -> Vec<StructuredRecord> {
    (0..count)
        .map(|index| unit_record(index, false, None))
        .collect()
}

fn unit_records_with_mixed_reward_anchor(count: usize) -> Vec<StructuredRecord> {
    (0..count)
        .map(|index| unit_record(index, false, Some(index % 2 == 0)))
        .collect()
}

fn unit_record(
    index: usize,
    reward_anchor: bool,
    mixed_reward_bool: Option<bool>,
) -> StructuredRecord {
    let pair = index / 2;
    let positive = index % 2 == 0;
    let tech_tiers = ["tier1", "tier2", "tier3", "tier4"];
    let role_tags = ["frontline", "support", "worker", "ranged"];
    let mut fields = BTreeMap::from([
        text("unit_id", &format!("unit_{index:03}")),
        text("faction_id", &format!("faction_{}", pair % 4)),
        text("unit_type", if positive { "infantry" } else { "siege" }),
        text("tech_tier", tech_tiers[pair % tech_tiers.len()]),
        u64v("hit_points", 100 + ((pair % 8) as u64 * 10)),
        u64v("attack_damage", (1 + (pair % 4) as u64) * 10),
        u64v("armor", 5 + (pair % 8) as u64),
        f64v(
            "move_speed",
            if positive {
                3.0 + (pair % 5) as f64 * 0.03
            } else {
                9.0 + (pair % 5) as f64 * 0.03
            },
        ),
        u64v("supply_cost", 1 + (pair % 4) as u64),
        boolv("is_flying", pair % 2 == 0),
        text("role_tags", role_tags[pair % role_tags.len()]),
        i64v("spawn_time", CREATED_AT as i64 + index as i64 * 60),
    ]);
    if reward_anchor {
        fields.extend([
            text("playtest.outcome.reward.kind", "reward"),
            f64v(
                "playtest.outcome.reward.value",
                if positive {
                    100.0 + index as f64 * 0.01
                } else {
                    10.0 + index as f64 * 0.01
                },
            ),
            text(
                "playtest.outcome.reward.source",
                "issue1392-synthetic-playtest",
            ),
            f64v("playtest.outcome.reward.confidence", 1.0),
            u64v(
                "playtest.outcome.reward.observed_at",
                CREATED_AT + index as u64,
            ),
        ]);
    }
    if let Some(bool_value) = mixed_reward_bool {
        fields.extend([
            text("playtest.outcome.reward.kind", "reward"),
            if bool_value {
                boolv("playtest.outcome.reward.value", true)
            } else {
                f64v("playtest.outcome.reward.value", index as f64)
            },
            text("playtest.outcome.reward.source", "issue1392-mixed-reward"),
            f64v("playtest.outcome.reward.confidence", 1.0),
            u64v(
                "playtest.outcome.reward.observed_at",
                CREATED_AT + index as u64,
            ),
        ]);
    }
    StructuredRecord::new("gameplay.unit", fields).expect("unit record")
}

fn text(name: &str, value: &str) -> (String, StructuredValue) {
    (name.to_string(), StructuredValue::Text(value.to_string()))
}

fn u64v(name: &str, value: u64) -> (String, StructuredValue) {
    (name.to_string(), StructuredValue::U64(value))
}

fn i64v(name: &str, value: i64) -> (String, StructuredValue) {
    (name.to_string(), StructuredValue::I64(value))
}

fn f64v(name: &str, value: f64) -> (String, StructuredValue) {
    (name.to_string(), StructuredValue::F64(value))
}

fn boolv(name: &str, value: bool) -> (String, StructuredValue) {
    (name.to_string(), StructuredValue::Bool(value))
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FD5".parse().unwrap()
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1392_structured_assay").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

fn reset_issue1392_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1392_structured_assay")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1392 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!(
            "failed to reset issue1392 fsv path {}: {error}",
            path.display()
        ),
    }
}
