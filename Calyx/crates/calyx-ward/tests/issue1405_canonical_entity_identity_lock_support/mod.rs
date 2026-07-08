use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{CxId, FixedClock, SlotId, VaultId};
use calyx_ledger::decode;
use calyx_ward::{
    CanonicalEntityCandidate, CanonicalEntityIdentityLock, GuardId, GuardPolicy, GuardProfile,
    MatchedSlots, NoveltyAction, WardError,
};
use serde::Serialize;
use serde_json::{Value, json};

pub const CREATED_AT: u64 = 1_405_000;
pub const PANEL_VERSION: u64 = 1_405;
pub const SLOT_LORE: SlotId = SlotId::new(1);
pub const SLOT_STATS: SlotId = SlotId::new(2);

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
        b"issue1405-canonical-entity-identity-lock".to_vec(),
        VaultOptions::default(),
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1405 vault")
}

pub fn lock() -> CanonicalEntityIdentityLock {
    CanonicalEntityIdentityLock {
        canonical_cx: cx(1),
        entity_id: "hero_captain".to_string(),
        entity_kind: "unit".to_string(),
        guard_profile: profile(NoveltyAction::RejectClosed),
        matched_slots: matched_slots(),
    }
}

pub fn bad_action_lock() -> CanonicalEntityIdentityLock {
    let mut lock = lock();
    lock.guard_profile = profile(NoveltyAction::NewRegion);
    lock
}

pub fn accepted_candidate() -> CanonicalEntityCandidate {
    candidate(
        10,
        vec![1.0, 0.0],
        vec![1.0, 0.0],
        lowered_artifact("accepted"),
    )
}

pub fn lore_drift_candidate() -> CanonicalEntityCandidate {
    candidate(
        20,
        cos_vector(0.42),
        vec![1.0, 0.0],
        lowered_artifact("lore_drift"),
    )
}

pub fn stat_drift_candidate() -> CanonicalEntityCandidate {
    candidate(
        30,
        vec![1.0, 0.0],
        cos_vector(0.40),
        lowered_artifact("stat_drift"),
    )
}

pub fn missing_slot_candidate() -> CanonicalEntityCandidate {
    let mut candidate = accepted_candidate();
    candidate.produced_slots.remove(&SLOT_STATS);
    candidate
}

pub fn scalar_artifact_candidate() -> CanonicalEntityCandidate {
    let mut candidate = accepted_candidate();
    candidate.lowered_artifact = json!("not-structured");
    candidate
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

fn candidate(
    seed: u8,
    lore_vec: Vec<f32>,
    stats_vec: Vec<f32>,
    lowered_artifact: Value,
) -> CanonicalEntityCandidate {
    CanonicalEntityCandidate {
        content_id: cx(seed),
        agent_id: "agent-issue1405".to_string(),
        lowered_artifact,
        produced_slots: BTreeMap::from([(SLOT_LORE, lore_vec), (SLOT_STATS, stats_vec)]),
        high_stakes: false,
    }
}

fn lowered_artifact(mode: &str) -> Value {
    json!({
        "entity_id": "hero_captain",
        "entity_kind": "unit",
        "mode": mode,
        "lore": {
            "title": "Captain of the Dawn Watch",
            "faction": "watch"
        },
        "stats": {
            "hp": 42,
            "attack": 7,
            "speed": 3
        }
    })
}

fn profile(action: NoveltyAction) -> GuardProfile {
    GuardProfile {
        guard_id: guard_id(),
        panel_version: PANEL_VERSION,
        domain: "issue1405-canonical-entity".to_string(),
        tau: BTreeMap::from([(SLOT_LORE, 0.70), (SLOT_STATS, 0.65)]),
        required_slots: vec![SLOT_LORE, SLOT_STATS],
        policy: GuardPolicy::AllRequired,
        calibration: None,
        novelty_action: action,
    }
}

fn matched_slots() -> MatchedSlots {
    BTreeMap::from([(SLOT_LORE, vec![1.0, 0.0]), (SLOT_STATS, vec![1.0, 0.0])])
}

fn cos_vector(cos: f32) -> Vec<f32> {
    vec![cos, (1.0_f32 - cos * cos).sqrt()]
}

fn scan_count(vault: &AsterVault<FixedClock>, snapshot: u64, cf: ColumnFamily) -> usize {
    vault.scan_cf_at(snapshot, cf).unwrap().len()
}

fn guard_id() -> GuardId {
    "018f48a4-9a79-74d2-8a5c-9ad7f6b8c405"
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
            .map(|name| name.to_string_lossy() == "issue1405_canonical_entity_identity_lock")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1405 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("failed to reset issue1405 path {}: {error}", path.display()),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
