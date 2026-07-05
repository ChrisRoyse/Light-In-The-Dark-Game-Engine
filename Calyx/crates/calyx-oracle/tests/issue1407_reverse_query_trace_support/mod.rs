use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use calyx_aster::cf::{ColumnFamily, base_key, recurrence_key};
use calyx_aster::dedup::{EpochSecs, OccurrenceId};
use calyx_aster::recurrence::{
    Occurrence, OccurrenceContext, StoredRecurrenceRow, encode_recurrence_row,
};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    AnchorValue, Constellation, CxFlags, CxId, FixedClock, InputRef, LedgerRef, Modality, VaultId,
    content_address,
};
use calyx_ledger::decode;
use calyx_oracle::{
    DomainId, ORACLE_ACTION_METADATA_KEY, ORACLE_DOMAIN_METADATA_KEY, ORACLE_EFFECT_METADATA_KEY,
    ORACLE_STRUCTURAL_CONFIDENCE_METADATA_KEY, OracleError, REVERSE_QUERY_TRACE_KEY_PREFIX,
};
use serde::Serialize;
use serde_json::{Value, json};

pub const CREATED_AT: u64 = 1_407_000;
pub const DOMAIN: &str = "issue1407-balance";
pub const WRONG_DOMAIN: &str = "issue1407-other";
pub const ANSWER: &str = "player_churn";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct AggregateState {
    pub base_rows: usize,
    pub recurrence_rows: usize,
    pub graph_rows: usize,
    pub trace_rows: usize,
    pub ledger_rows: usize,
}

pub fn create_vault(root: &Path) -> AsterVault<FixedClock> {
    reset_path(root);
    fs::create_dir_all(root).unwrap();
    AsterVault::new_durable_with_clock(
        root.join("vault"),
        vault_id(),
        b"issue1407-reverse-query-trace".to_vec(),
        VaultOptions::default(),
        clock(),
    )
    .expect("create issue1407 vault")
}

pub fn clock() -> FixedClock {
    FixedClock::new(CREATED_AT)
}

pub fn domain() -> DomainId {
    DomainId::from(DOMAIN)
}

pub fn seed_happy_trace(vault: &AsterVault<FixedClock>) {
    write_recurrence_edge(vault, DOMAIN, "shop_price_hike", ANSWER, true, 4);
    write_recurrence_edge(vault, DOMAIN, "reward_cut", ANSWER, true, 2);
    write_structural_edge(vault, DOMAIN, "ui_confusion", ANSWER, 0.33);
    vault.flush().unwrap();
}

pub fn seed_malformed_recurrence(vault: &AsterVault<FixedClock>) {
    let cx_id = cx_id(DOMAIN, "bad_context", ANSWER);
    write_base(vault, DOMAIN, cx_id, "bad_context", None);
    vault
        .write_cf(
            ColumnFamily::Recurrence,
            recurrence_key(cx_id, 0),
            encode_recurrence_row(&StoredRecurrenceRow::Occurrence(Occurrence {
                id: OccurrenceId(0),
                t_k: EpochSecs(1_000),
                context: OccurrenceContext::new(b"not-json".to_vec()).unwrap(),
            }))
            .unwrap(),
        )
        .unwrap();
    vault.flush().unwrap();
}

pub fn seed_wrong_domain(vault: &AsterVault<FixedClock>) {
    write_recurrence_edge(vault, WRONG_DOMAIN, "shop_price_hike", ANSWER, true, 3);
    vault.flush().unwrap();
}

pub fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        base_rows: scan_count(vault, snapshot, ColumnFamily::Base),
        recurrence_rows: scan_count(vault, snapshot, ColumnFamily::Recurrence),
        graph_rows: scan_count(vault, snapshot, ColumnFamily::Graph),
        trace_rows: raw_trace_rows(vault).len(),
        ledger_rows: scan_count(vault, snapshot, ColumnFamily::Ledger),
    }
}

pub fn raw_trace_rows(vault: &AsterVault<FixedClock>) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Graph)
        .unwrap()
        .into_iter()
        .filter(|(key, _)| key.starts_with(REVERSE_QUERY_TRACE_KEY_PREFIX))
        .map(|(key, value)| {
            let row: calyx_oracle::ReverseQueryTraceRow =
                serde_json::from_slice(&value).expect("decode reverse query trace row");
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

pub fn source_rows(vault: &AsterVault<FixedClock>) -> Value {
    json!({
        "base": raw_source_rows(vault, ColumnFamily::Base),
        "recurrence": raw_source_rows(vault, ColumnFamily::Recurrence),
    })
}

pub fn edge_json(before: AggregateState, after: AggregateState, error: OracleError) -> Value {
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

fn write_recurrence_edge(
    vault: &AsterVault<FixedClock>,
    domain: &str,
    action: &str,
    outcome: &str,
    grounded: bool,
    count: u64,
) {
    let cx_id = cx_id(domain, action, outcome);
    write_base(vault, domain, cx_id, action, None);
    for index in 0..count {
        let occurrence = Occurrence {
            id: OccurrenceId(index),
            t_k: EpochSecs(1_000 + index as i64),
            context: OccurrenceContext::new(edge_context(domain, action, outcome, grounded))
                .unwrap(),
        };
        vault
            .write_cf(
                ColumnFamily::Recurrence,
                recurrence_key(cx_id, index),
                encode_recurrence_row(&StoredRecurrenceRow::Occurrence(occurrence)).unwrap(),
            )
            .unwrap();
    }
}

fn write_structural_edge(
    vault: &AsterVault<FixedClock>,
    domain: &str,
    action: &str,
    outcome: &str,
    confidence: f32,
) {
    let cx_id = cx_id(domain, action, "structural");
    write_base(
        vault,
        domain,
        cx_id,
        action,
        Some((AnchorValue::Text(outcome.to_string()), confidence)),
    );
}

fn write_base(
    vault: &AsterVault<FixedClock>,
    domain: &str,
    cx_id: CxId,
    action: &str,
    structural: Option<(AnchorValue, f32)>,
) {
    let mut metadata = BTreeMap::from([
        (ORACLE_DOMAIN_METADATA_KEY.to_string(), domain.to_string()),
        (ORACLE_ACTION_METADATA_KEY.to_string(), action.to_string()),
    ]);
    let mut flags = CxFlags::default();
    if let Some((answer, confidence)) = structural {
        flags.ungrounded = true;
        metadata.insert(
            ORACLE_EFFECT_METADATA_KEY.to_string(),
            serde_json::to_string(&answer).unwrap(),
        );
        metadata.insert(
            ORACLE_STRUCTURAL_CONFIDENCE_METADATA_KEY.to_string(),
            confidence.to_string(),
        );
    }
    let cx = Constellation {
        cx_id,
        vault_id: vault.vault_id(),
        panel_version: 1_407,
        created_at: CREATED_AT,
        input_ref: InputRef {
            hash: [cx_id.as_bytes()[0]; 32],
            pointer: None,
            redacted: false,
        },
        modality: Modality::Structured,
        slots: BTreeMap::new(),
        scalars: BTreeMap::new(),
        metadata,
        anchors: Vec::new(),
        provenance: LedgerRef {
            seq: 0,
            hash: [0; 32],
        },
        flags,
    };
    vault
        .write_cf(
            ColumnFamily::Base,
            base_key(cx_id),
            encode::encode_constellation_base(&cx).unwrap(),
        )
        .unwrap();
}

fn edge_context(domain: &str, action: &str, outcome: &str, grounded: bool) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "action": action,
        "consequences": [{
            "action_or_event": outcome,
            "domain": domain,
            "outcome": { "value": AnchorValue::Text(outcome.to_string()) },
            "grounded": grounded,
            "provisional": !grounded
        }]
    }))
    .unwrap()
}

fn raw_source_rows(vault: &AsterVault<FixedClock>, cf: ColumnFamily) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), cf)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            json!({
                "key_hex": hex(&key),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value_len": value.len(),
            })
        })
        .collect()
}

fn scan_count(vault: &AsterVault<FixedClock>, snapshot: u64, cf: ColumnFamily) -> usize {
    vault.scan_cf_at(snapshot, cf).unwrap().len()
}

fn cx_id(domain: &str, action: &str, outcome: &str) -> CxId {
    CxId::from_bytes(content_address([
        domain.as_bytes(),
        action.as_bytes(),
        outcome.as_bytes(),
    ]))
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn reset_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1407_reverse_query_trace")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1407 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("failed to reset issue1407 path {}: {error}", path.display()),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
