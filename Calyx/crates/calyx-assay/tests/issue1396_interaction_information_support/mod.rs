use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_assay::{
    StructuredInteractionInformationConfig, StructuredInteractionInformationTriple,
    TotalCorrelationConfig,
};
use calyx_aster::cf::{ColumnFamily, base_key, slot_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    AbsentReason, Constellation, CxFlags, CxId, FixedClock, InputRef, LedgerRef, Modality, SlotId,
    SlotVector, VaultId, VaultStore,
};
use serde_json::json;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

pub const ISSUE: u64 = 1_396;
pub const CREATED_AT: u64 = 1_396_000;
pub const PANEL_VERSION: u32 = 1_396;
pub const SAMPLE_COUNT: usize = 260;
pub const SYNERGY_SAMPLE_COUNT: usize = 800;
pub const SLOT_DAMAGE: SlotId = SlotId::new(1);
pub const SLOT_THREAT: SlotId = SlotId::new(2);
pub const SLOT_HEAT: SlotId = SlotId::new(3);
pub const SLOT_LOAD: SlotId = SlotId::new(4);
pub const SLOT_COOLDOWN: SlotId = SlotId::new(5);
pub const SLOT_COMBO: SlotId = SlotId::new(6);

pub fn prepared_vault(root: &Path, n: usize, mode: SlotMode) -> AsterVault<FixedClock> {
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

pub fn prepared_synergy_vault(root: &Path, n: usize) -> AsterVault<FixedClock> {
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
pub enum SlotMode {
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

pub fn config() -> StructuredInteractionInformationConfig {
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

pub fn synergy_config() -> StructuredInteractionInformationConfig {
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

pub fn triple() -> StructuredInteractionInformationTriple {
    StructuredInteractionInformationTriple {
        label: "damage_threat_heat".to_string(),
        slot_a: SLOT_DAMAGE,
        slot_b: SLOT_THREAT,
        slot_c: SLOT_HEAT,
    }
}

pub fn synergy_triple() -> StructuredInteractionInformationTriple {
    StructuredInteractionInformationTriple {
        label: "load_cooldown_combo".to_string(),
        slot_a: SLOT_LOAD,
        slot_b: SLOT_COOLDOWN,
        slot_c: SLOT_COMBO,
    }
}

pub fn source_proof(
    vault: &AsterVault<FixedClock>,
    sample_indexes: &[usize],
) -> Vec<serde_json::Value> {
    source_proof_for_slots(vault, sample_indexes, [SLOT_DAMAGE, SLOT_THREAT, SLOT_HEAT])
}

pub fn source_proof_for_slots(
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

pub fn raw_assay_row(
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
pub struct AggregateState {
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

pub fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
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

pub fn edge_json(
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

pub fn assert_edge_preserved(edge: &serde_json::Value, code: &str) {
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

pub fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1396_interaction_information").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

pub fn reset_issue1396_path(path: &Path) {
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
