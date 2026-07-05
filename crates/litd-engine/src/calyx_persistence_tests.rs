use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::json;

use crate::calyx_persistence::{
    EngineCalyxDatabase, EngineCalyxDatabaseConfig, EngineCalyxPersistenceError, EngineCalyxRecord,
    EngineCalyxRecordKind,
};

#[test]
fn calyx_aster_database_persists_engine_editor_records() {
    let vault_dir = unique_vault_dir("happy");
    let db = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir)).unwrap();
    let records = [
        record(EngineCalyxRecordKind::Project, "issue1115-project"),
        record(EngineCalyxRecordKind::World, "issue1115-world"),
        record(EngineCalyxRecordKind::Object, "issue1115-object"),
        record(EngineCalyxRecordKind::AssetMetadata, "issue1115-asset"),
        record(EngineCalyxRecordKind::Save, "issue1115-save"),
        record(EngineCalyxRecordKind::Provenance, "issue1115-provenance"),
    ];

    let mut seqs = Vec::new();
    let mut first_sha = String::new();
    for record in &records {
        let write = db.put_record(record).unwrap();
        let read = db.get_record(record.kind, &record.id).unwrap();
        assert_eq!(read.payload, record.payload);
        assert_eq!(read.provenance, record.provenance);
        assert_eq!(read.sha256, write.sha256);
        assert_eq!(
            read.row_key,
            format!("{}/{}", record.kind.as_str(), record.id)
        );
        assert!(read.graph_rows >= 2);
        if first_sha.is_empty() {
            first_sha = read.sha256.clone();
        }
        seqs.push(read.seq);
    }

    println!(
        "issue1115_calyx_db records={} vault={} seqs={:?} first_sha={}",
        records.len(),
        vault_dir.display(),
        seqs,
        first_sha
    );
}

#[test]
fn calyx_aster_database_rejects_invalid_inputs_loudly() {
    let vault_dir = unique_vault_dir("invalid");
    let db = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir)).unwrap();

    match db.put_record(&EngineCalyxRecord::new(
        EngineCalyxRecordKind::Project,
        "",
        json!({"name": "missing id"}),
        provenance(),
    )) {
        Err(EngineCalyxPersistenceError::InvalidRecord { field, reason }) => {
            assert_eq!(field, "id");
            assert!(reason.contains("non-empty"));
        }
        other => panic!("expected invalid id, got {other:?}"),
    }

    match db.put_record(&EngineCalyxRecord::new(
        EngineCalyxRecordKind::World,
        "missing-provenance",
        json!({"name": "missing provenance"}),
        json!({}),
    )) {
        Err(EngineCalyxPersistenceError::InvalidRecord { field, reason }) => {
            assert_eq!(field, "provenance");
            assert!(reason.contains("non-empty"));
        }
        other => panic!("expected invalid provenance, got {other:?}"),
    }

    match db.get_record(EngineCalyxRecordKind::Save, "missing-save") {
        Err(EngineCalyxPersistenceError::MissingRecord { kind, id }) => {
            assert_eq!(kind, EngineCalyxRecordKind::Save);
            assert_eq!(id, "missing-save");
        }
        other => panic!("expected missing record, got {other:?}"),
    }

    let file_path = unique_vault_dir("file-parent").with_extension("txt");
    fs::write(&file_path, b"not a vault").unwrap();
    match EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&file_path)) {
        Err(EngineCalyxPersistenceError::InvalidConfig { field, reason }) => {
            assert_eq!(field, "vault_dir");
            assert!(reason.contains("expected a Calyx Aster vault directory"));
        }
        other => panic!("expected invalid vault path, got {other:?}"),
    }
}

fn record(kind: EngineCalyxRecordKind, id: &str) -> EngineCalyxRecord {
    EngineCalyxRecord::new(
        kind,
        id,
        json!({
            "name": id,
            "kind": kind.as_str(),
            "source": "issue1115"
        }),
        provenance(),
    )
}

fn provenance() -> serde_json::Value {
    json!({
        "source_issue": 1115,
        "source_path": "crates/litd-engine/src/calyx_persistence_tests.rs",
        "grounding": "synthetic known input/output"
    })
}

fn unique_vault_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "litd-issue1115-{label}-{}-{nanos}",
        std::process::id()
    ))
}
