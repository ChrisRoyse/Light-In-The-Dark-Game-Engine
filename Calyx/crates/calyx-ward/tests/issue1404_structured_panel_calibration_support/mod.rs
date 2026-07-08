use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{FixedClock, SlotId, VaultId};
use calyx_ledger::decode;
use calyx_ward::{
    CalibrationInput, GuardId, GuardPolicy, GuardProfile, MIN_BAD_SCORES, NoveltyAction, SlotKind,
    StructuredPanelCalibrationConfig, WardError,
};
use serde::Serialize;
use serde_json::{Value, json};

pub const CREATED_AT: u64 = 1_404_000;
pub const PANEL_VERSION: u64 = 1_404;
pub const ALPHA: f32 = 0.05;
pub const SLOT_IDENTITY: SlotId = SlotId::new(1);
pub const SLOT_CONTENT: SlotId = SlotId::new(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct AggregateState {
    pub guard_rows: usize,
    pub ledger_rows: usize,
}

pub fn create_vault(root: &Path) -> AsterVault<FixedClock> {
    reset_path(root);
    fs::create_dir_all(root).unwrap();
    AsterVault::new_durable_with_clock(
        root.join("vault"),
        vault_id(),
        b"issue1404-structured-panel-calibration".to_vec(),
        VaultOptions::default(),
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1404 vault")
}

pub fn config() -> StructuredPanelCalibrationConfig {
    StructuredPanelCalibrationConfig {
        panel_id: "issue1404_panel".to_string(),
        lowered_panel: lowered_panel(),
        profile_template: profile_template(),
        inputs: calibration_inputs(),
        alpha: ALPHA,
    }
}

pub fn insufficient_config() -> StructuredPanelCalibrationConfig {
    let mut config = config();
    config.inputs[0].bad_scores.truncate(MIN_BAD_SCORES - 1);
    config
}

pub fn duplicate_slot_config() -> StructuredPanelCalibrationConfig {
    let mut config = config();
    config.inputs[1].slot = config.inputs[0].slot;
    config
}

pub fn loose_identity_config() -> StructuredPanelCalibrationConfig {
    let mut config = config();
    config.inputs[0].target_far = 0.05;
    config
}

pub fn scalar_panel_config() -> StructuredPanelCalibrationConfig {
    let mut config = config();
    config.lowered_panel = json!("not-a-structured-panel");
    config
}

pub fn profile_template() -> GuardProfile {
    GuardProfile {
        guard_id: guard_id(),
        panel_version: PANEL_VERSION,
        domain: "issue1404-structured-panel".to_string(),
        tau: BTreeMap::new(),
        required_slots: Vec::new(),
        policy: GuardPolicy::AllRequired,
        calibration: None,
        novelty_action: NoveltyAction::RejectClosed,
    }
}

pub fn calibration_inputs() -> Vec<CalibrationInput> {
    vec![
        calibration_input(SLOT_IDENTITY, SlotKind::Identity, 0.01),
        calibration_input(SLOT_CONTENT, SlotKind::Content, 0.03),
    ]
}

pub fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        guard_rows: scan_count(vault, snapshot, ColumnFamily::Guard),
        ledger_rows: scan_count(vault, snapshot, ColumnFamily::Ledger),
    }
}

pub fn raw_guard_rows(vault: &AsterVault<FixedClock>) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Guard)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            let row: calyx_ward::StructuredPanelCalibrationRow =
                serde_json::from_slice(&value).expect("decode calibration row");
            json!({
                "key_hex": hex(&key),
                "value_hex": hex(&value),
                "key_blake3": blake3::hash(&key).to_hex().to_string(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value_len": value.len(),
                "decoded": row,
            })
        })
        .collect()
}

pub fn raw_ledger_rows(vault: &AsterVault<FixedClock>) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Ledger)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            let entry = decode(&value).expect("decode ledger row");
            let payload: Value = serde_json::from_slice(&entry.payload).expect("ledger json");
            json!({
                "key_hex": hex(&key),
                "value_hex": hex(&value),
                "key_blake3": blake3::hash(&key).to_hex().to_string(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value_len": value.len(),
                "seq": entry.seq,
                "kind": entry.kind.as_str(),
                "actor": format!("{:?}", entry.actor),
                "subject": format!("{:?}", entry.subject),
                "payload": payload,
                "entry_hash_hex": hex(&entry.entry_hash),
                "hash_verified": entry.verify(),
            })
        })
        .collect()
}

pub fn edge_json(before: AggregateState, after: AggregateState, error: WardError) -> Value {
    json!({
        "before": before,
        "after": after,
        "error_code": error.code(),
        "error_message": error.to_string(),
    })
}

pub fn assert_edge_preserved(edge: &Value, code: &str) {
    assert_eq!(edge["error_code"], code);
    assert_eq!(edge["before"], edge["after"]);
}

fn lowered_panel() -> Value {
    json!({
        "panel": "issue1404_panel",
        "entity_kind": "unit",
        "slots": [
            {"slot": 1, "kind": "identity", "source": "canonical archetype"},
            {"slot": 2, "kind": "content", "source": "mechanics semantics"}
        ]
    })
}

fn calibration_input(slot: SlotId, slot_kind: SlotKind, target_far: f32) -> CalibrationInput {
    CalibrationInput {
        slot,
        good_scores: (0..100).map(|index| 0.80 + index as f32 * 0.001).collect(),
        bad_scores: (0..100).map(|index| 0.30 + index as f32 * 0.003).collect(),
        slot_kind,
        target_far,
    }
}

fn scan_count(vault: &AsterVault<FixedClock>, snapshot: u64, cf: ColumnFamily) -> usize {
    vault.scan_cf_at(snapshot, cf).unwrap().len()
}

fn guard_id() -> GuardId {
    "018f48a4-9a79-74d2-8a5c-9ad7f6b8c404"
        .parse()
        .expect("valid guard id")
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn reset_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1404_structured_panel_calibration")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1404 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("failed to reset issue1404 path {}: {error}", path.display()),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
