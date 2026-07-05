use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_assay::{
    AssayStore, AssaySubject, EstimatorKind, IISign, StructuredInteractionInformationConfig,
    StructuredInteractionInformationTriple, TotalCorrelationConfig,
    materialize_structured_interaction_information,
};
use calyx_aster::cf::{ColumnFamily, base_key, slot_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    AbsentReason, Constellation, CxFlags, CxId, FixedClock, InputRef, LedgerRef, Modality, SlotId,
    SlotVector, VaultId, VaultStore,
};
use serde_json::json;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const ISSUE: u64 = 1_396;
const CREATED_AT: u64 = 1_396_000;
const PANEL_VERSION: u32 = 1_396;
const SAMPLE_COUNT: usize = 260;
const SYNERGY_SAMPLE_COUNT: usize = 800;
const SLOT_DAMAGE: SlotId = SlotId::new(1);
const SLOT_THREAT: SlotId = SlotId::new(2);
const SLOT_HEAT: SlotId = SlotId::new(3);
const SLOT_LOAD: SlotId = SlotId::new(4);
const SLOT_COOLDOWN: SlotId = SlotId::new(5);
const SLOT_COMBO: SlotId = SlotId::new(6);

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

fn prepared_vault(root: &Path, n: usize, mode: SlotMode) -> AsterVault<FixedClock> {
    let vault = create_vault(root);
    let base = base_signal(n);
    for (idx, value) in base.iter().copied().enumerate() {
        let threat = value + 0.012 * normalish(idx as u64, 71);
        let heat = value + 0.012 * normalish(idx as u64, 89);
        put_sample(&vault, idx, value, threat, heat, mode);
    }
    vault.flush().unwrap();
    vault
}

fn prepared_synergy_vault(root: &Path, n: usize) -> AsterVault<FixedClock> {
    let vault = create_vault(root);
    for idx in 0..n {
        let load = normalish(idx as u64, 503);
        let cooldown = normalish(idx as u64, 607);
        let combo = load * cooldown + 0.01 * normalish(idx as u64, 709);
        put_synergy_sample(&vault, idx, load, cooldown, combo);
    }
    vault.flush().unwrap();
    vault
}

#[derive(Clone, Copy, Debug)]
enum SlotMode {
    Dense,
    MissingHeat,
    AbsentHeat,
}

fn put_sample(
    vault: &AsterVault<FixedClock>,
    idx: usize,
    damage: f32,
    threat: f32,
    heat: f32,
    mode: SlotMode,
) {
    let id = cx(idx);
    let mut slots = BTreeMap::from([
        (SLOT_DAMAGE, scalar_slot(damage)),
        (SLOT_THREAT, scalar_slot(threat)),
    ]);
    match mode {
        SlotMode::Dense => {
            slots.insert(SLOT_HEAT, scalar_slot(heat));
        }
        SlotMode::MissingHeat => {}
        SlotMode::AbsentHeat => {
            slots.insert(
                SLOT_HEAT,
                SlotVector::Absent {
                    reason: AbsentReason::NotApplicable,
                },
            );
        }
    }
    let cx = Constellation {
        cx_id: id,
        vault_id: vault_id(),
        panel_version: PANEL_VERSION,
        created_at: CREATED_AT + idx as u64,
        input_ref: InputRef {
            hash: blake3::hash(format!("issue1396-sample-{idx}").as_bytes())
                .as_bytes()
                .to_owned(),
            pointer: Some(format!("game://match/issue1396/{idx}")),
            redacted: false,
        },
        modality: Modality::Structured,
        slots,
        scalars: BTreeMap::new(),
        metadata: BTreeMap::from([
            (
                "structured.entity_type".to_string(),
                "gameplay.tick".to_string(),
            ),
            ("stat.damage".to_string(), format!("{damage:.6}")),
            ("stat.threat".to_string(), format!("{threat:.6}")),
            ("stat.heat".to_string(), format!("{heat:.6}")),
        ]),
        anchors: Vec::new(),
        provenance: LedgerRef {
            seq: 0,
            hash: [0; 32],
        },
        flags: CxFlags::default(),
    };
    vault.put(cx).unwrap();
}

fn put_synergy_sample(
    vault: &AsterVault<FixedClock>,
    idx: usize,
    load: f32,
    cooldown: f32,
    combo: f32,
) {
    let id = cx(idx);
    let cx = Constellation {
        cx_id: id,
        vault_id: vault_id(),
        panel_version: PANEL_VERSION,
        created_at: CREATED_AT + idx as u64,
        input_ref: InputRef {
            hash: blake3::hash(format!("issue1396-synergy-sample-{idx}").as_bytes())
                .as_bytes()
                .to_owned(),
            pointer: Some(format!("game://match/issue1396-synergy/{idx}")),
            redacted: false,
        },
        modality: Modality::Structured,
        slots: BTreeMap::from([
            (SLOT_LOAD, scalar_slot(load)),
            (SLOT_COOLDOWN, scalar_slot(cooldown)),
            (SLOT_COMBO, scalar_slot(combo)),
        ]),
        scalars: BTreeMap::new(),
        metadata: BTreeMap::from([
            (
                "structured.entity_type".to_string(),
                "gameplay.tick".to_string(),
            ),
            ("stat.load".to_string(), format!("{load:.6}")),
            ("stat.cooldown".to_string(), format!("{cooldown:.6}")),
            ("stat.combo".to_string(), format!("{combo:.6}")),
        ]),
        anchors: Vec::new(),
        provenance: LedgerRef {
            seq: 0,
            hash: [0; 32],
        },
        flags: CxFlags::default(),
    };
    vault.put(cx).unwrap();
}

fn scalar_slot(value: f32) -> SlotVector {
    SlotVector::Dense {
        dim: 1,
        data: vec![value],
    }
}

fn config() -> StructuredInteractionInformationConfig {
    StructuredInteractionInformationConfig {
        corpus_shard: "issue1396-game-field-triples".to_string(),
        panel_version: PANEL_VERSION,
        max_rows: 512,
        estimator: TotalCorrelationConfig {
            bootstrap_resamples: 20,
            ..TotalCorrelationConfig::default()
        },
    }
}

fn synergy_config() -> StructuredInteractionInformationConfig {
    StructuredInteractionInformationConfig {
        corpus_shard: "issue1396-game-field-synergy".to_string(),
        panel_version: PANEL_VERSION,
        max_rows: 1_024,
        estimator: TotalCorrelationConfig {
            bootstrap_resamples: 20,
            ..TotalCorrelationConfig::default()
        },
    }
}

fn triple() -> StructuredInteractionInformationTriple {
    StructuredInteractionInformationTriple {
        label: "damage_threat_heat".to_string(),
        slot_a: SLOT_DAMAGE,
        slot_b: SLOT_THREAT,
        slot_c: SLOT_HEAT,
    }
}

fn synergy_triple() -> StructuredInteractionInformationTriple {
    StructuredInteractionInformationTriple {
        label: "load_cooldown_combo".to_string(),
        slot_a: SLOT_LOAD,
        slot_b: SLOT_COOLDOWN,
        slot_c: SLOT_COMBO,
    }
}

fn source_proof(
    vault: &AsterVault<FixedClock>,
    sample_indexes: &[usize],
) -> Vec<serde_json::Value> {
    source_proof_for_slots(vault, sample_indexes, [SLOT_DAMAGE, SLOT_THREAT, SLOT_HEAT])
}

fn source_proof_for_slots(
    vault: &AsterVault<FixedClock>,
    sample_indexes: &[usize],
    slots: [SlotId; 3],
) -> Vec<serde_json::Value> {
    sample_indexes
        .iter()
        .map(|sample| {
            let id = cx(*sample);
            let base = vault
                .read_cf_at(vault.latest_seq(), ColumnFamily::Base, &base_key(id))
                .unwrap()
                .expect("base row");
            let decoded = encode::decode_constellation_base(&base).unwrap();
            let hydrated = vault.get(id, vault.latest_seq()).unwrap();
            json!({
                "cx_id": id.to_string(),
                "base_blake3": blake3::hash(&base).to_hex().to_string(),
                "panel_version": decoded.panel_version,
                "modality": format!("{:?}", decoded.modality),
                "slot_rows": [
                    slot_proof(vault, id, slots[0]),
                    slot_proof(vault, id, slots[1]),
                    slot_proof(vault, id, slots[2]),
                ],
                "hydrated_values": {
                    "a": dense_value(&hydrated, slots[0]),
                    "b": dense_value(&hydrated, slots[1]),
                    "c": dense_value(&hydrated, slots[2]),
                }
            })
        })
        .collect()
}

fn slot_proof(vault: &AsterVault<FixedClock>, id: CxId, slot: SlotId) -> serde_json::Value {
    let bytes = vault
        .read_cf_at(vault.latest_seq(), ColumnFamily::slot(slot), &slot_key(id))
        .unwrap()
        .expect("slot row");
    json!({
        "slot": slot.get(),
        "value_blake3": blake3::hash(&bytes).to_hex().to_string(),
        "value_len": bytes.len(),
    })
}

fn dense_value(cx: &Constellation, slot: SlotId) -> f32 {
    cx.slots.get(&slot).unwrap().as_dense().unwrap()[0]
}

fn raw_assay_row(
    vault: &AsterVault<FixedClock>,
    snapshot: u64,
    expected: &calyx_assay::AssayRow,
) -> serde_json::Value {
    let rows = vault.scan_cf_at(snapshot, ColumnFamily::Assay).unwrap();
    let (key, value) = rows
        .into_iter()
        .find(|(_, value)| {
            serde_json::from_slice::<calyx_assay::AssayRow>(value).is_ok_and(|row| row == *expected)
        })
        .expect("raw assay row");
    let decoded: serde_json::Value = serde_json::from_slice(&value).unwrap();
    json!({
        "key_blake3": blake3::hash(&key).to_hex().to_string(),
        "value_blake3": blake3::hash(&value).to_hex().to_string(),
        "value_len": value.len(),
        "decoded": decoded,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
struct AggregateState {
    base_rows: usize,
    slot_damage_rows: usize,
    slot_threat_rows: usize,
    slot_heat_rows: usize,
    slot_load_rows: usize,
    slot_cooldown_rows: usize,
    slot_combo_rows: usize,
    assay_rows: usize,
    ledger_rows: usize,
}

fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        base_rows: scan_count(vault, snapshot, ColumnFamily::Base),
        slot_damage_rows: scan_count(vault, snapshot, ColumnFamily::slot(SLOT_DAMAGE)),
        slot_threat_rows: scan_count(vault, snapshot, ColumnFamily::slot(SLOT_THREAT)),
        slot_heat_rows: scan_count(vault, snapshot, ColumnFamily::slot(SLOT_HEAT)),
        slot_load_rows: scan_count(vault, snapshot, ColumnFamily::slot(SLOT_LOAD)),
        slot_cooldown_rows: scan_count(vault, snapshot, ColumnFamily::slot(SLOT_COOLDOWN)),
        slot_combo_rows: scan_count(vault, snapshot, ColumnFamily::slot(SLOT_COMBO)),
        assay_rows: scan_count(vault, snapshot, ColumnFamily::Assay),
        ledger_rows: scan_count(vault, snapshot, ColumnFamily::Ledger),
    }
}

fn scan_count(vault: &AsterVault<FixedClock>, snapshot: u64, cf: ColumnFamily) -> usize {
    vault.scan_cf_at(snapshot, cf).unwrap().len()
}

fn edge_json(
    before: AggregateState,
    after: AggregateState,
    error: calyx_core::CalyxError,
) -> serde_json::Value {
    json!({
        "before": before,
        "after": after,
        "error_code": error.code,
        "error_message": error.message,
        "error_remediation": error.remediation,
    })
}

fn assert_edge_preserved(edge: &serde_json::Value, code: &str) {
    assert_eq!(edge["error_code"], code);
    assert_eq!(edge["before"], edge["after"]);
}

fn create_vault(root: &Path) -> AsterVault<FixedClock> {
    reset_issue1396_path(root);
    fs::create_dir_all(root).unwrap();
    AsterVault::new_durable_with_clock(
        &root.join("vault"),
        vault_id(),
        b"issue1396-interaction-information".to_vec(),
        VaultOptions::default(),
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1396 vault")
}

fn base_signal(n: usize) -> Vec<f32> {
    (0..n)
        .map(|t| {
            let phase = t as f32 / 19.0;
            4.0 * normalish(t as u64, 13) + phase.sin() + 0.4 * (2.0 * phase).cos()
        })
        .collect()
}

fn normalish(t: u64, salt: u64) -> f32 {
    (0..6).map(|offset| noise(t, salt + offset)).sum::<f32>() - 3.0
}

fn noise(t: u64, salt: u64) -> f32 {
    let mut x = t
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(salt.wrapping_mul(0xBF58_476D_1CE4_E5B9));
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    ((x ^ (x >> 31)) & 0xffff) as f32 / 65_535.0
}

fn cx(seed: usize) -> CxId {
    CxId::from_input(
        format!("issue1396-structured-row-{seed}").as_bytes(),
        PANEL_VERSION,
        b"issue1396",
    )
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1396_interaction_information").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

fn reset_issue1396_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1396_interaction_information")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1396 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!(
            "failed to reset issue1396 fsv path {}: {error}",
            path.display()
        ),
    }
}
