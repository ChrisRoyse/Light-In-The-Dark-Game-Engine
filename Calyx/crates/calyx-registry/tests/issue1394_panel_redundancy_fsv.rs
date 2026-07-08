use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_assay::{AssayStore, AssaySubject};
use calyx_aster::cf::{ColumnFamily, base_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    AnchorKind, FixedClock, Panel, SlotState, StructuredRecord, StructuredValue, VaultId,
};
use calyx_registry::{
    IngestMicrobatchController, StructuredPanelRedundancyConfig, SwapController, game_unit_default,
    ingest_structured_records, load_vault_panel_state, materialize_panel_template,
    measure_structured_panel_redundancy, persist_vault_panel_state,
};
use serde_json::json;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const ISSUE: u64 = 1_394;
const CREATED_AT: u64 = 1_394_000;
const HAPPY_SAMPLE_COUNT: usize = 500;
const UNDERPOWERED_SAMPLE_COUNT: usize = 64;
const CLASS_COUNT: usize = 10;

#[test]
fn issue1394_structured_panel_redundancy_fsv() {
    let root = fsv_root();
    reset_issue1394_path(&root);
    fs::create_dir_all(&root).expect("create issue1394 fsv root");

    let happy = happy_path(&root.join("happy"));
    let underpowered = edge_underpowered_tc_preserves_state(&root.join("edge-underpowered"));
    let missing_anchor = edge_missing_anchor_preserves_state(&root.join("edge-missing-anchor"));
    let single_slot = edge_single_slot_preserves_state(&root.join("edge-single-slot"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "durable Aster Base CF and Slot CF rows feed structured panel total correlation; durable Aster Assay CF EnsembleCard row is reloaded and byte-proofed before the run is accepted",
        "happy": happy,
        "edges": {
            "underpowered_tc_preserves_state": underpowered,
            "missing_anchor_preserves_state": missing_anchor,
            "single_slot_preserves_state": single_slot,
        },
    });
    let readback_path = root.join("issue1394-panel-redundancy-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).expect("serialize readback"),
    )
    .expect("write issue1394 readback");

    assert_eq!(readback["happy"]["input_count"], HAPPY_SAMPLE_COUNT);
    assert_eq!(readback["happy"]["before"]["base_rows"], HAPPY_SAMPLE_COUNT);
    assert_eq!(readback["happy"]["before"]["assay"]["cf_rows"], 0);
    assert_eq!(readback["happy"]["after"]["assay"]["cf_rows"], 1);
    assert_eq!(readback["happy"]["after"]["assay"]["loaded_store_rows"], 1);
    assert_eq!(readback["happy"]["run"]["persisted_rows"], 1);
    assert_eq!(
        readback["happy"]["run"]["tc_result"]["provisional"]
            .as_bool()
            .unwrap(),
        false
    );
    assert!(
        readback["happy"]["run"]["tc_result"]["tc"]
            .as_f64()
            .unwrap()
            >= 0.0
    );
    assert!(
        readback["happy"]["run"]["tc_result"]["n_eff"]
            .as_f64()
            .unwrap()
            <= readback["happy"]["run"]["slot_count"].as_f64().unwrap()
    );
    assert_eq!(
        readback["happy"]["run"]["redundancy_pair_count"],
        pair_count(
            readback["happy"]["run"]["slot_count"]
                .as_u64()
                .unwrap()
                .try_into()
                .unwrap()
        )
    );
    assert_eq!(
        readback["happy"]["run"]["slot_decision_count"],
        readback["happy"]["run"]["slot_count"]
    );
    assert!(
        readback["happy"]["run"]["decision_counts"]["park"]
            .as_u64()
            .unwrap()
            + readback["happy"]["run"]["decision_counts"]["retire"]
                .as_u64()
                .unwrap()
            > 0
    );
    assert_edge_preserved(&readback["edges"]["underpowered_tc_preserves_state"]);
    assert_edge_preserved(&readback["edges"]["missing_anchor_preserves_state"]);
    assert_edge_preserved(&readback["edges"]["single_slot_preserves_state"]);
    assert_eq!(
        readback["edges"]["underpowered_tc_preserves_state"]["error_code"],
        "CALYX_TC_INSUFFICIENT_SAMPLES"
    );
    assert_eq!(
        readback["edges"]["missing_anchor_preserves_state"]["error_code"],
        "CALYX_ASSAY_INSUFFICIENT_SAMPLES"
    );
    assert_eq!(
        readback["edges"]["single_slot_preserves_state"]["error_code"],
        "CALYX_ASSAY_INSUFFICIENT_SAMPLES"
    );

    println!("ISSUE1394_FSV_ROOT={}", root.display());
    println!("ISSUE1394_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());
}

fn happy_path(root: &Path) -> serde_json::Value {
    reset_issue1394_path(root);
    fs::create_dir_all(root).expect("create happy root");
    let vault_dir = root.join("vault");
    let (vault, panel, registry) = materialized_unit_vault(&vault_dir, false);
    persist_vault_panel_state(&vault_dir, &panel, &registry).expect("persist initial panel");
    let loaded_before = load_vault_panel_state(&vault_dir).expect("load initial panel");
    let records = unit_records_with_label_anchor(HAPPY_SAMPLE_COUNT);
    let commit = ingest_structured_records(
        &vault,
        &loaded_before.panel,
        &loaded_before.registry,
        &records,
        &IngestMicrobatchController::default(),
        CREATED_AT + 10,
    )
    .expect("ingest grounded redundancy records");
    assert_eq!(commit.input_count, HAPPY_SAMPLE_COUNT);
    let before_assay = AssayStore::load_from_vault(&vault).expect("load empty assay");
    let before = state_readback(&vault, &loaded_before.panel, &before_assay);

    let run = measure_structured_panel_redundancy(
        &vault,
        &loaded_before.panel,
        redundancy_config("issue1394-game-unit-redundancy"),
    )
    .expect("measure structured panel redundancy");
    persist_vault_panel_state(&vault_dir, &loaded_before.panel, &loaded_before.registry)
        .expect("persist unchanged panel after redundancy measurement");
    let loaded_after = load_vault_panel_state(&vault_dir).expect("load unchanged panel");
    let loaded_assay = AssayStore::load_from_vault(&vault).expect("load redundancy assay row");
    let after = state_readback(&vault, &loaded_after.panel, &loaded_assay);
    let base_row_proof = base_row_proof(&vault, &commit.ids);
    let assay_row_proof = assay_row_proof(&vault, &loaded_assay);
    let row = loaded_assay
        .get(&run.cache_key, &AssaySubject::EnsembleCard)
        .expect("redundancy ensemble-card row readback");

    json!({
        "input_count": records.len(),
        "commit_count": commit.ids.len(),
        "commit_id_sample": commit.ids.iter().take(5).map(ToString::to_string).collect::<Vec<_>>(),
        "panel_version": loaded_before.panel.version,
        "non_retired_slot_count": loaded_before.panel.slots.iter().filter(|slot| slot.state != SlotState::Retired).count(),
        "before": before,
        "after": after,
        "run": run_json(&run),
        "assay_payload": row.payload,
        "base_row_proof": base_row_proof,
        "assay_row_proof": assay_row_proof,
    })
}

fn edge_underpowered_tc_preserves_state(root: &Path) -> serde_json::Value {
    run_edge_case(
        root,
        unit_records_with_label_anchor(UNDERPOWERED_SAMPLE_COUNT),
        false,
        AnchorKind::Label("redundancy_result".to_string()),
        UNDERPOWERED_SAMPLE_COUNT,
    )
}

fn edge_missing_anchor_preserves_state(root: &Path) -> serde_json::Value {
    run_edge_case(
        root,
        unit_records_without_anchor(HAPPY_SAMPLE_COUNT),
        false,
        AnchorKind::Label("redundancy_result".to_string()),
        HAPPY_SAMPLE_COUNT,
    )
}

fn edge_single_slot_preserves_state(root: &Path) -> serde_json::Value {
    run_edge_case(
        root,
        unit_records_with_label_anchor(HAPPY_SAMPLE_COUNT),
        true,
        AnchorKind::Label("redundancy_result".to_string()),
        HAPPY_SAMPLE_COUNT,
    )
}

fn run_edge_case(
    root: &Path,
    records: Vec<StructuredRecord>,
    single_slot: bool,
    anchor: AnchorKind,
    expected_input: usize,
) -> serde_json::Value {
    reset_issue1394_path(root);
    fs::create_dir_all(root).expect("create edge root");
    let vault_dir = root.join("vault");
    let (vault, panel, registry) = materialized_unit_vault(&vault_dir, single_slot);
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
    .expect("edge ingest should succeed before redundancy validation");
    assert_eq!(commit.input_count, expected_input);
    let before_assay = AssayStore::load_from_vault(&vault).expect("load empty edge assay");
    let before = state_readback(&vault, &loaded_before.panel, &before_assay);

    let error = measure_structured_panel_redundancy(
        &vault,
        &loaded_before.panel,
        redundancy_config_with_anchor(anchor, "issue1394-edge"),
    )
    .expect_err("edge redundancy should fail closed");

    persist_vault_panel_state(&vault_dir, &loaded_before.panel, &loaded_before.registry)
        .expect("persist unchanged edge panel");
    let loaded_after = load_vault_panel_state(&vault_dir).expect("load unchanged edge panel");
    let after_assay = AssayStore::load_from_vault(&vault).expect("reload edge assay");
    let after = state_readback(&vault, &loaded_after.panel, &after_assay);

    json!({
        "input_count": records.len(),
        "commit_count": commit.ids.len(),
        "commit_id_sample": commit.ids.iter().take(5).map(ToString::to_string).collect::<Vec<_>>(),
        "before": before,
        "after": after,
        "error_code": error.code,
        "error_message": error.message,
        "error_remediation": error.remediation,
    })
}

fn run_json(run: &calyx_registry::StructuredPanelRedundancyRun) -> serde_json::Value {
    json!({
        "source_snapshot_seq": run.source_snapshot_seq,
        "redundancy_write_seq": run.redundancy_write_seq,
        "sample_count": run.sample_count,
        "slot_count": run.slot_count,
        "persisted_rows": run.persisted_rows,
        "cache_key": &run.cache_key,
        "tc_result": &run.tc_result,
        "n_eff_report": &run.n_eff_report,
        "redundancy_pair_count": run.redundancy_pairs.len(),
        "redundancy_pairs_sample": run.redundancy_pairs.iter().take(10).collect::<Vec<_>>(),
        "slot_decision_count": run.slot_decisions.len(),
        "slot_decisions": &run.slot_decisions,
        "decision_counts": &run.decision_counts,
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
                "corpus_shard": row.cache_key.corpus_shard,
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
                "decoded_subject": decoded["subject"],
                "decoded_estimator": decoded["estimate"]["estimator"],
                "decoded_payload_source": decoded["payload"]["source"],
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
    single_slot: bool,
) -> (AsterVault<FixedClock>, Panel, calyx_registry::Registry) {
    reset_issue1394_path(vault_dir);
    let materialized = materialize_panel_template(&game_unit_default(), CREATED_AT)
        .expect("materialize game unit panel");
    assert!(materialized.inactive_unmaterialized_slots.is_empty());
    let mut controller = SwapController::new(materialized.panel);
    let mut retire_slots = controller
        .panel()
        .slots
        .iter()
        .filter(|slot| {
            slot.retrieval_only
                || slot.slot_key.key().ends_with(".reference_hash")
                || matches!(
                    slot.slot_key.key(),
                    "game_unit.unit_type.categorical_one_hot"
                        | "game_unit.stat_vector.record_vector"
                )
        })
        .map(|slot| slot.slot_id)
        .collect::<Vec<_>>();
    if single_slot {
        let keep = controller
            .panel()
            .slots
            .iter()
            .find(|slot| !retire_slots.contains(&slot.slot_id))
            .map(|slot| slot.slot_id)
            .expect("single-slot fixture keep slot");
        let extra_retire = controller
            .panel()
            .slots
            .iter()
            .filter(|slot| slot.slot_id != keep && !retire_slots.contains(&slot.slot_id))
            .map(|slot| slot.slot_id)
            .collect::<Vec<_>>();
        retire_slots.extend(extra_retire);
    }
    retire_slots.sort_unstable_by_key(|slot| slot.get());
    retire_slots.dedup();
    for slot in retire_slots {
        controller
            .retire_lens(slot, CREATED_AT + 1)
            .expect("retire redundancy fixture slot");
    }
    let panel = controller.panel().clone();
    let non_retired = panel
        .slots
        .iter()
        .filter(|slot| slot.state != SlotState::Retired)
        .count();
    if single_slot {
        assert_eq!(non_retired, 1);
    } else {
        assert_eq!(non_retired, 10);
    }
    let vault = AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue1394-panel-redundancy".to_vec(),
        VaultOptions {
            panel: Some(panel.clone()),
            ..VaultOptions::default()
        },
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1394 vault");
    (vault, panel, materialized.registry)
}

fn redundancy_config(corpus_shard: &str) -> StructuredPanelRedundancyConfig {
    redundancy_config_with_anchor(
        AnchorKind::Label("redundancy_result".to_string()),
        corpus_shard,
    )
}

fn redundancy_config_with_anchor(
    anchor: AnchorKind,
    corpus_shard: &str,
) -> StructuredPanelRedundancyConfig {
    StructuredPanelRedundancyConfig::new(anchor, corpus_shard).with_tc_bootstrap_resamples(1)
}

fn unit_records_with_label_anchor(count: usize) -> Vec<StructuredRecord> {
    (0..count)
        .map(|index| unit_record(index, AnchorMode::Label))
        .collect()
}

fn unit_records_without_anchor(count: usize) -> Vec<StructuredRecord> {
    (0..count)
        .map(|index| unit_record(index, AnchorMode::None))
        .collect()
}

#[derive(Clone, Copy)]
enum AnchorMode {
    Label,
    None,
}

fn unit_record(index: usize, anchor_mode: AnchorMode) -> StructuredRecord {
    let pair = index / 2;
    let positive = index % 2 == 0;
    let tech_tiers = ["tier1", "tier2", "tier3", "tier4"];
    let role_tags = ["frontline", "support", "worker", "ranged"];
    let mut fields = BTreeMap::from([
        text("unit_id", &format!("unit_{index:04}")),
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
    if matches!(anchor_mode, AnchorMode::Label) {
        let class = format!("redundancy_result_{:02}", index % CLASS_COUNT);
        fields.extend([
            text(
                "playtest.outcome.redundancy.kind",
                "label:redundancy_result",
            ),
            text("playtest.outcome.redundancy.value", &class),
            text(
                "playtest.outcome.redundancy.source",
                "issue1394-synthetic-playtest",
            ),
            f64v("playtest.outcome.redundancy.confidence", 1.0),
            u64v(
                "playtest.outcome.redundancy.observed_at",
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

fn pair_count(slot_count: usize) -> usize {
    slot_count.saturating_mul(slot_count.saturating_sub(1)) / 2
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FD6".parse().unwrap()
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1394_panel_redundancy").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

fn reset_issue1394_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1394_panel_redundancy")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1394 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!(
            "failed to reset issue1394 fsv path {}: {error}",
            path.display()
        ),
    }
}
