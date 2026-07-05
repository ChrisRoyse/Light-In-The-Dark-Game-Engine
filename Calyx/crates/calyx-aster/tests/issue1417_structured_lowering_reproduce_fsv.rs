use std::fs;
use std::path::PathBuf;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::structured_lowering::{
    StructuredLoweredArtifactRecord, StructuredLoweringDraft, StructuredLoweringKind,
    structured_lowered_artifact_key,
};
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{CxId, FixedClock, LedgerRef, VaultId};
use calyx_ledger::{EntryKind, SubjectId, decode as decode_ledger};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use ulid::Ulid;

const VAULT_SALT: &[u8] = b"issue-1417-structured-reproduce";

#[test]
fn issue1417_lowered_structured_values_carry_ledger_ref_and_reproduce() {
    let dir = fsv_dir("issue1417_structured_lowering_reproduce");
    fs::create_dir_all(&dir).unwrap();
    let vault_id = VaultId::from_ulid(Ulid::from_bytes([0x17; 16]));
    let vault = AsterVault::new_durable_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        VaultOptions::default(),
        FixedClock::new(1_417_000),
    )
    .unwrap();

    let source = cx(0x17);
    let commits = [
        draft(
            StructuredLoweringKind::Kernel,
            source,
            json!({"kernel_ids":["unit.a"],"recall":1.0}),
        ),
        draft(
            StructuredLoweringKind::Bits,
            source,
            json!({"panel_sufficiency":1.1,"bits":0.9}),
        ),
        draft(
            StructuredLoweringKind::Association,
            source,
            json!({"edges":[{"from":"unit.a","to":"item.b","weight":0.7}]}),
        ),
        draft(
            StructuredLoweringKind::ImputedValue,
            source,
            json!({"field":"rarity","value":"rare","confidence":0.8}),
        ),
        draft(
            StructuredLoweringKind::Prediction,
            source,
            json!({"event":"spawn","t_hat":44,"interval":[40,48]}),
        ),
    ]
    .into_iter()
    .map(|draft| {
        vault
            .materialize_structured_lowered_artifact(draft)
            .unwrap()
    })
    .collect::<Vec<_>>();

    let happy_counts = counts(&vault);
    assert_eq!(happy_counts.graph_rows, 20);
    assert_eq!(happy_counts.ledger_rows, 5);
    for commit in &commits {
        assert_eq!(commit.record.ledger_ref, commit.ledger_ref);
        assert!(commit.ledger_ref.hash.iter().any(|byte| *byte != 0));
        let report = vault
            .reproduce_structured_lowered_artifact(vault.latest_seq(), &commit.record.artifact_id)
            .unwrap();
        assert!(report.bit_parity);
        assert_eq!(report.ledger_ref, commit.ledger_ref);
        assert_eq!(report.source_commit_seq, commit.write_seq);
        assert_eq!(report.original_hash, report.reproduced_hash);
    }
    vault.flush().unwrap();
    let committed_seq = vault.latest_seq();
    drop(vault);

    let reader = AsterVault::open_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        reader_options(),
        FixedClock::new(1_417_100),
    )
    .unwrap();
    assert_eq!(reader.latest_seq(), committed_seq);
    assert_eq!(counts(&reader), happy_counts);
    let happy_graph = commits
        .iter()
        .map(|commit| graph_row(&reader, &commit.record.artifact_id))
        .collect::<Vec<_>>();
    let happy_ledger = ledger_rows(&reader);
    assert_eq!(happy_ledger.len(), 5);
    let happy_reproduce = commits
        .iter()
        .map(|commit| {
            serde_json::to_value(
                reader
                    .reproduce_structured_lowered_artifact(
                        reader.latest_seq(),
                        &commit.record.artifact_id,
                    )
                    .unwrap(),
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    drop(reader);

    let edge_vault = AsterVault::open_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        VaultOptions::default(),
        FixedClock::new(1_417_200),
    )
    .unwrap();
    let missing_artifact = edge_vault
        .reproduce_structured_lowered_artifact(edge_vault.latest_seq(), &"ab".repeat(32))
        .unwrap_err();
    let mut missing_ledger = commits[0].record.clone();
    missing_ledger.ledger_ref = LedgerRef {
        seq: 9_999,
        hash: [0x91; 32],
    };
    write_record(&edge_vault, &missing_ledger);
    let missing_ledger_error = edge_vault
        .reproduce_structured_lowered_artifact(edge_vault.latest_seq(), &missing_ledger.artifact_id)
        .unwrap_err();
    let mut wrong_ledger = commits[1].record.clone();
    wrong_ledger.ledger_ref = commits[2].ledger_ref.clone();
    write_record(&edge_vault, &wrong_ledger);
    let wrong_ledger_error = edge_vault
        .reproduce_structured_lowered_artifact(edge_vault.latest_seq(), &wrong_ledger.artifact_id)
        .unwrap_err();
    let mut tampered_material = commits[3].record.clone();
    tampered_material.domain = "gameplay-tampered".to_string();
    write_record(&edge_vault, &tampered_material);
    let tampered_material_error = edge_vault
        .reproduce_structured_lowered_artifact(
            edge_vault.latest_seq(),
            &tampered_material.artifact_id,
        )
        .unwrap_err();
    let edge_counts = counts(&edge_vault);

    let report_path = dir.join("issue1417-structured-lowering-reproduce-readback.json");
    let report = json!({
        "issue": 1417,
        "source_of_truth": "read-only Aster Graph CF lowered artifact rows, Aster Ledger CF rows, and reproduce readback through LedgerRef",
        "vault_dir": dir.display().to_string(),
        "committed_seq": committed_seq,
        "happy_counts": happy_counts,
        "edge_counts": edge_counts,
        "happy_graph": happy_graph,
        "happy_ledger": happy_ledger,
        "happy_reproduce": happy_reproduce,
        "edges": [
            {"name":"missing_artifact_fails_closed", "actual_code": missing_artifact.code},
            {"name":"missing_ledger_ref_fails_closed", "actual_code": missing_ledger_error.code},
            {"name":"wrong_ledger_ref_fails_closed", "actual_code": wrong_ledger_error.code},
            {"name":"tampered_material_fails_closed", "actual_code": tampered_material_error.code}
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
    println!("ISSUE1417_FSV_ROOT={}", dir.display());
    println!("ISSUE1417_READBACK={}", report_path.display());
    println!("ISSUE1417_READBACK_SHA256={report_sha256}");
    println!("ISSUE1417_READBACK_BLAKE3={report_blake3}");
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
        producer: "issue1417_fsv".to_string(),
        source_cx_ids: vec![source],
        source_fingerprints: vec!["source-snapshot-1417".to_string()],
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
        "ledger_ref": {
            "seq": record.ledger_ref.seq,
            "hash": hex(&record.ledger_ref.hash),
        },
        "payload_blake3": record.payload_blake3,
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
            assert!(matches!(entry.subject, SubjectId::Query(_)));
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

fn write_record(vault: &AsterVault<FixedClock>, record: &StructuredLoweredArtifactRecord) {
    vault
        .write_cf(
            ColumnFamily::Graph,
            structured_lowered_artifact_key(&record.artifact_id).unwrap(),
            serde_json::to_vec(record).unwrap(),
        )
        .unwrap();
}

fn reader_options() -> VaultOptions {
    VaultOptions {
        restore_mvcc_rows: true,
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
