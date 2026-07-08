use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use calyx_core::{Anchor, AnchorKind, AnchorValue};
use serde_json::json;

use crate::{
    calyx_content::{
        EngineCalyxContentError, EngineCalyxContentStore, EngineContentKind, EngineContentRecord,
        EngineContentSource,
    },
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
};

#[test]
fn calyx_content_constellations_cover_world_content_and_assets() {
    let (store, vault_dir) = content_store("all-kinds");
    let records = [
        content(EngineContentKind::Unit, "unit-footman"),
        content(EngineContentKind::Ability, "ability-firebolt"),
        content(EngineContentKind::Item, "item-iron-sword"),
        content(EngineContentKind::Trigger, "trigger-enter-town"),
        content(EngineContentKind::Terrain, "terrain-ashen-road"),
        content(EngineContentKind::Story, "story-opening"),
        content(EngineContentKind::Lore, "lore-dawnward"),
        content(EngineContentKind::Asset, "asset-knight-mesh"),
    ];

    let mut seqs = Vec::new();
    let mut first_cx = String::new();
    for record in &records {
        let write = store.put_content(record).unwrap();
        let editor = store
            .get_content_for_editor(record.kind, &record.id)
            .unwrap();
        assert_eq!(editor.payload, record.payload);
        assert_eq!(
            editor.constellation.modality,
            calyx_core::Modality::Structured
        );
        assert_eq!(editor.constellation.anchors.len(), 1);
        assert_eq!(editor.lowering.source_cx_id, editor.cx_id);
        assert_eq!(
            editor.lowering.hot_path_policy,
            "frozen_fingerprinted_data_only"
        );
        assert_eq!(editor.database.sha256, write.database.sha256);
        if first_cx.is_empty() {
            first_cx = editor.cx_id.clone();
        }
        seqs.push(editor.database.seq);
    }

    println!(
        "issue1116_content_constellations kinds={} seqs={:?} first_cx={} vault={}",
        records.len(),
        seqs,
        first_cx,
        vault_dir.display()
    );
}

#[test]
fn editor_and_engine_queries_share_the_same_calyx_constellation() {
    let (store, _vault_dir) = content_store("query");
    let record = content(EngineContentKind::Ability, "ability-frost-nova");
    store.put_content(&record).unwrap();

    let editor = store
        .get_content_for_editor(EngineContentKind::Ability, "ability-frost-nova")
        .unwrap();
    let engine = store
        .lowered_content_for_engine(EngineContentKind::Ability, "ability-frost-nova")
        .unwrap();

    assert_eq!(editor.cx_id, engine.source_cx_id);
    assert_eq!(editor.input_sha256, engine.fingerprint);
    assert_eq!(engine.source_kind, EngineContentKind::Ability);
    assert_eq!(engine.source_id, "ability-frost-nova");
    assert!(
        engine
            .artifact_id
            .starts_with("lowered://engine-content/ability/")
    );
}

#[test]
fn invalid_calyx_content_fails_loud() {
    let (store, _vault_dir) = content_store("invalid");
    let mut missing_id = content(EngineContentKind::Unit, "unit-valid");
    missing_id.id.clear();
    match store.put_content(&missing_id) {
        Err(EngineCalyxContentError::InvalidContent { field, reason }) => {
            assert_eq!(field, "id");
            assert!(reason.contains("non-empty"));
        }
        other => panic!("expected invalid content id, got {other:?}"),
    }

    let mut missing_source = content(EngineContentKind::Story, "story-valid");
    missing_source.source.path.clear();
    match store.put_content(&missing_source) {
        Err(EngineCalyxContentError::InvalidContent { field, reason }) => {
            assert_eq!(field, "source.path");
            assert!(reason.contains("non-empty"));
        }
        other => panic!("expected invalid source path, got {other:?}"),
    }

    match store.get_content_for_editor(EngineContentKind::Asset, "missing-asset") {
        Err(EngineCalyxContentError::Persistence(_)) => {}
        other => panic!("expected missing content persistence error, got {other:?}"),
    }
}

fn content_store(label: &str) -> (EngineCalyxContentStore, PathBuf) {
    let vault_dir = unique_vault_dir(label);
    let db = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir)).unwrap();
    (EngineCalyxContentStore::new(db), vault_dir)
}

fn content(kind: EngineContentKind, id: &str) -> EngineContentRecord {
    EngineContentRecord {
        kind,
        id: id.to_string(),
        display_name: id.replace('-', " "),
        payload: json!({
            "id": id,
            "kind": kind.as_str(),
            "known_value": 4,
            "expected_value": 4
        }),
        source: EngineContentSource {
            path: format!("synthetic://issue1116/{}", id),
            author: "issue1116-test".to_string(),
            source_hash: stable_source_hash(id),
        },
        anchors: vec![Anchor {
            kind: AnchorKind::TestPass,
            value: AnchorValue::Bool(true),
            source: "issue1116_known_io".to_string(),
            observed_at: 1_786_000_000,
            confidence: 1.0,
        }],
    }
}

fn stable_source_hash(id: &str) -> String {
    litd_hash::sha256_hex(format!("issue1116:{id}").as_bytes())
}

fn unique_vault_dir(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "litd-issue1116-{label}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&root);
    root
}
