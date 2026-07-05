use std::fs;
use std::path::PathBuf;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::structured_lowering::{
    CALYX_STRUCTURED_LOWERING_INVALID, StructuredLoweringDraft, StructuredLoweringKind,
    structured_lowered_artifact_key,
};
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{CxId, FixedClock, VaultId};
use calyx_ledger::{EntryKind, decode as decode_ledger};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use ulid::Ulid;

const VAULT_SALT: &[u8] = b"issue-1416-structured-lowering";

#[test]
fn issue1416_structured_intelligence_lowering_valve_persists_fingerprinted_artifacts() {
    let dir = fsv_dir("issue1416_structured_lowering_valve");
    fs::create_dir_all(&dir).unwrap();
    let vault_id = VaultId::from_ulid(Ulid::from_bytes([0x16; 16]));
    let vault = AsterVault::new_durable_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        VaultOptions::default(),
        FixedClock::new(1_416_000),
    )
    .unwrap();

    let before = counts(&vault);
    let source = cx(1);
    let commits = [
        draft(
            StructuredLoweringKind::Kernel,
            source,
            json!({"kernel_ids":["unit.alpha","item.relic"],"recall":1.0}),
        ),
        draft(
            StructuredLoweringKind::Bits,
            source,
            json!({"panel_sufficiency":1.25,"anchor_entropy":1.0,"slot_bits":[0.4,0.85]}),
        ),
        draft(
            StructuredLoweringKind::Association,
            source,
            json!({"edges":[{"from":"unit.alpha","to":"item.relic","weight":0.91}]}),
        ),
        draft(
            StructuredLoweringKind::ImputedValue,
            source,
            json!({"cx_id":source,"field":"rarity","value":"legendary","confidence":0.88}),
        ),
        draft(
            StructuredLoweringKind::Prediction,
            source,
            json!({"event":"relic_respawn","t_hat":1416123,"interval":[1416100,1416146]}),
        ),
    ]
    .into_iter()
    .map(|draft| {
        vault
            .materialize_structured_lowered_artifact(draft)
            .unwrap()
    })
    .collect::<Vec<_>>();

    assert!(commits.iter().all(|commit| !commit.reused_existing));
    assert!(
        commits
            .iter()
            .all(|commit| commit.record.artifact_id.len() == 64)
    );
    assert!(commits.iter().all(|commit| {
        commit.record.artifact_id == commit.record.artifact_blake3
            && commit.record.payload_blake3.len() == 64
    }));
    let after_happy = counts(&vault);
    assert_eq!(after_happy.graph_rows, before.graph_rows + 20);
    assert_eq!(after_happy.ledger_rows, before.ledger_rows + 5);

    let duplicate = vault
        .materialize_structured_lowered_artifact(draft(
            StructuredLoweringKind::Kernel,
            source,
            json!({"kernel_ids":["unit.alpha","item.relic"],"recall":1.0}),
        ))
        .unwrap();
    assert!(duplicate.reused_existing);
    assert_eq!(duplicate.record.artifact_id, commits[0].record.artifact_id);
    assert_eq!(counts(&vault), after_happy);

    let empty_payload_error = vault
        .materialize_structured_lowered_artifact(StructuredLoweringDraft {
            payload: json!({}),
            ..draft(StructuredLoweringKind::Bits, source, json!({"ok":true}))
        })
        .unwrap_err();
    assert_eq!(empty_payload_error.code, CALYX_STRUCTURED_LOWERING_INVALID);
    assert_eq!(counts(&vault), after_happy);

    let no_source_error = vault
        .materialize_structured_lowered_artifact(StructuredLoweringDraft {
            source_cx_ids: Vec::new(),
            source_fingerprints: Vec::new(),
            ..draft(
                StructuredLoweringKind::Prediction,
                source,
                json!({"ok":true}),
            )
        })
        .unwrap_err();
    assert_eq!(no_source_error.code, CALYX_STRUCTURED_LOWERING_INVALID);
    assert_eq!(counts(&vault), after_happy);

    let invalid_domain_error = vault
        .materialize_structured_lowered_artifact(StructuredLoweringDraft {
            domain: "bad domain".to_string(),
            ..draft(
                StructuredLoweringKind::Association,
                source,
                json!({"ok":true}),
            )
        })
        .unwrap_err();
    assert_eq!(invalid_domain_error.code, CALYX_STRUCTURED_LOWERING_INVALID);
    assert_eq!(counts(&vault), after_happy);

    vault.flush().unwrap();
    let committed_seq = vault.latest_seq();
    drop(vault);

    let reader = AsterVault::new_durable_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        reader_options(),
        FixedClock::new(1_416_900),
    )
    .unwrap();
    assert_eq!(reader.latest_seq(), committed_seq);
    assert_eq!(counts(&reader), after_happy);
    assert_eq!(
        reader
            .structured_lowered_artifacts_for_domain(reader.latest_seq(), "gameplay")
            .unwrap()
            .len(),
        5
    );
    assert_eq!(
        reader
            .structured_lowered_artifacts_for_source(reader.latest_seq(), source)
            .unwrap()
            .len(),
        5
    );
    for commit in &commits {
        assert_eq!(
            reader
                .structured_lowered_artifacts_for_kind(reader.latest_seq(), commit.record.kind)
                .unwrap()
                .len(),
            1
        );
        let readback = reader
            .get_structured_lowered_artifact(reader.latest_seq(), &commit.record.artifact_id)
            .unwrap()
            .expect("lowered artifact readback");
        assert_eq!(readback, commit.record);
    }

    let graph_readback = commits
        .iter()
        .map(|commit| graph_row(&reader, &commit.record.artifact_id))
        .collect::<Vec<_>>();
    let ledger_readback = ledger_rows(&reader);
    assert_eq!(ledger_readback.len(), 5);
    assert!(
        ledger_readback
            .iter()
            .all(|row| row["payload"]["mode"] == "structured_lowering")
    );

    let report_path = dir.join("issue1416-structured-lowering-valve-readback.json");
    let report = json!({
        "issue": 1416,
        "source_of_truth": "read-only Aster Graph CF lowered artifact rows plus Ledger CF provenance rows",
        "vault_dir": dir.display().to_string(),
        "committed_seq": committed_seq,
        "before": before,
        "after_happy": after_happy,
        "kinds": commits.iter().map(|commit| format!("{:?}", commit.record.kind)).collect::<Vec<_>>(),
        "artifact_ids": commits.iter().map(|commit| commit.record.artifact_id.clone()).collect::<Vec<_>>(),
        "graph_readback": graph_readback,
        "ledger_readback": ledger_readback,
        "edges": [
            {"name":"duplicate_payload_reuses_existing", "state_preserved": counts(&reader) == after_happy},
            {"name":"empty_payload_fails_closed", "actual_code": empty_payload_error.code},
            {"name":"missing_source_fails_closed", "actual_code": no_source_error.code},
            {"name":"invalid_domain_fails_closed", "actual_code": invalid_domain_error.code}
        ],
    });
    fs::write(&report_path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    let report_bytes = fs::read(&report_path).unwrap();
    let report_sha256 = hex(&Sha256::digest(&report_bytes));
    let report_blake3 = hex(blake3::hash(&report_bytes).as_bytes());
    fs::write(
        dir.join("BLAKE3SUMS"),
        format!("{report_blake3}  {}\n", report_path.display()),
    )
    .unwrap();
    println!("ISSUE1416_FSV_ROOT={}", dir.display());
    println!("ISSUE1416_READBACK={}", report_path.display());
    println!("ISSUE1416_READBACK_SHA256={report_sha256}");
    println!("ISSUE1416_READBACK_BLAKE3={report_blake3}");
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
struct Counts {
    graph_rows: usize,
    ledger_rows: usize,
}

fn counts(vault: &AsterVault<FixedClock>) -> Counts {
    Counts {
        graph_rows: vault
            .scan_cf_at(vault.latest_seq(), ColumnFamily::Graph)
            .unwrap()
            .len(),
        ledger_rows: vault
            .scan_cf_at(vault.latest_seq(), ColumnFamily::Ledger)
            .unwrap()
            .len(),
    }
}

fn draft(kind: StructuredLoweringKind, source: CxId, payload: Value) -> StructuredLoweringDraft {
    StructuredLoweringDraft {
        kind,
        domain: "gameplay".to_string(),
        producer: "issue1416_fsv".to_string(),
        source_cx_ids: vec![source],
        source_fingerprints: vec!["source-snapshot-1416".to_string()],
        payload,
    }
}

fn graph_row(vault: &AsterVault<FixedClock>, artifact_id: &str) -> Value {
    let key = structured_lowered_artifact_key(artifact_id).unwrap();
    let bytes = vault
        .read_cf_at(vault.latest_seq(), ColumnFamily::Graph, &key)
        .unwrap()
        .expect("Graph CF primary row");
    let record = calyx_aster::structured_lowering::decode_structured_lowered_artifact(&bytes)
        .expect("decode lowered artifact");
    json!({
        "artifact_id": artifact_id,
        "key_hex": hex(&key),
        "value_blake3": hex(blake3::hash(&bytes).as_bytes()),
        "kind": format!("{:?}", record.kind),
        "domain": record.domain,
        "payload_blake3": record.payload_blake3,
        "source_count": record.source_cx_ids.len(),
    })
}

fn ledger_rows(vault: &AsterVault<FixedClock>) -> Vec<Value> {
    let mut rows = vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Ledger)
        .unwrap()
        .into_iter()
        .map(|(key, bytes)| {
            let entry = decode_ledger(&bytes).unwrap();
            assert_eq!(entry.kind, EntryKind::Answer);
            let payload: Value = serde_json::from_slice(&entry.payload).unwrap();
            json!({
                "key_hex": hex(&key),
                "value_blake3": hex(blake3::hash(&bytes).as_bytes()),
                "seq": entry.seq,
                "entry_hash": hex(&entry.entry_hash),
                "payload": payload,
            })
        })
        .collect::<Vec<_>>();
    rows.sort_by_key(|row| row["seq"].as_u64().unwrap());
    rows
}

fn reader_options() -> VaultOptions {
    VaultOptions {
        restore_mvcc_rows: false,
        restore_ledger_hook: false,
        read_only: true,
        selected_cfs: Some(vec![ColumnFamily::Graph, ColumnFamily::Ledger]),
        ..VaultOptions::default()
    }
}

fn cx(seed: u8) -> CxId {
    CxId::from_bytes([seed; 16])
}

fn fsv_dir(name: &str) -> PathBuf {
    if let Some(path) = std::env::var_os("CALYX_FSV_ROOT") {
        return PathBuf::from(path);
    }
    std::env::temp_dir().join(format!(
        "calyx-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
