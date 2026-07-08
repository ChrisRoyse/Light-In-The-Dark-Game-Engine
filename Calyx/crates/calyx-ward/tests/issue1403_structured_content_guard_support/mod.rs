use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{CxId, FixedClock, SlotId, VaultId};
use calyx_ledger::decode;
use calyx_ward::{
    GuardId, GuardPolicy, GuardProfile, MatchedSlots, NoveltyAction, ProducedSlots,
    StructuredContentGuardInput, WardError,
};
use serde::Serialize;
use serde_json::{Value, json};

pub const CREATED_AT: u64 = 1_403_000;
pub const PANEL_VERSION: u64 = 1_403;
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
        b"issue1403-structured-content-guard".to_vec(),
        VaultOptions::default(),
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1403 vault")
}

pub fn profile(action: NoveltyAction) -> GuardProfile {
    GuardProfile {
        guard_id: guard_id(),
        panel_version: PANEL_VERSION,
        domain: "issue1403-structured-content".to_string(),
        tau: BTreeMap::from([(SLOT_IDENTITY, 0.70), (SLOT_CONTENT, 0.65)]),
        required_slots: vec![SLOT_IDENTITY, SLOT_CONTENT],
        policy: GuardPolicy::AllRequired,
        calibration: None,
        novelty_action: action,
    }
}

pub fn accepted_input() -> StructuredContentGuardInput {
    input_with_region(10, 0.91, 0.80)
}

pub fn ood_input(seed: u8) -> StructuredContentGuardInput {
    input_with_region(seed, 0.90, 0.40)
}

pub fn missing_slot_input() -> StructuredContentGuardInput {
    let mut input = accepted_input();
    input.produced_slots.remove(&SLOT_CONTENT);
    input
}

pub fn scalar_artifact_input() -> StructuredContentGuardInput {
    let mut input = accepted_input();
    input.lowered_artifact = json!("not-structured");
    input
}

pub fn empty_region_input(seed: u8) -> StructuredContentGuardInput {
    let mut input = input_with_region(seed, 0.90, 0.40);
    input.trusted_regions.clear();
    input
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
            let row: calyx_ward::StructuredContentGuardRow =
                serde_json::from_slice(&value).expect("decode guard row");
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

pub fn cx(seed: u8) -> CxId {
    CxId::from_bytes([seed; 16])
}

fn input_with_region(seed: u8, identity_cos: f32, content_cos: f32) -> StructuredContentGuardInput {
    StructuredContentGuardInput {
        content_id: cx(seed),
        agent_id: "agent-issue1403".to_string(),
        artifact_kind: "npc_state_patch".to_string(),
        lowered_artifact: json!({
            "entity": format!("npc-{seed}"),
            "patch": {
                "zone": "alpha",
                "morale": 0.82,
                "inventory": ["map", "lantern"],
            }
        }),
        produced_slots: produced_slots(),
        trusted_regions: vec![calyx_ward::TrustedRegion {
            cx_id: cx(1),
            slots: matched_slots(identity_cos, content_cos),
        }],
        high_stakes: false,
    }
}

fn produced_slots() -> ProducedSlots {
    BTreeMap::from([
        (SLOT_IDENTITY, vec![1.0, 0.0]),
        (SLOT_CONTENT, vec![1.0, 0.0]),
    ])
}

fn matched_slots(identity_cos: f32, content_cos: f32) -> MatchedSlots {
    BTreeMap::from([
        (SLOT_IDENTITY, cos_vector(identity_cos)),
        (SLOT_CONTENT, cos_vector(content_cos)),
    ])
}

fn cos_vector(cos: f32) -> Vec<f32> {
    vec![cos, (1.0_f32 - cos * cos).sqrt()]
}

fn scan_count(vault: &AsterVault<FixedClock>, snapshot: u64, cf: ColumnFamily) -> usize {
    vault.scan_cf_at(snapshot, cf).unwrap().len()
}

fn guard_id() -> GuardId {
    "018f48a4-9a79-74d2-8a5c-9ad7f6b8c140"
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
            .map(|name| name.to_string_lossy() == "issue1403_structured_content_guard")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1403 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("failed to reset issue1403 path {}: {error}", path.display()),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
