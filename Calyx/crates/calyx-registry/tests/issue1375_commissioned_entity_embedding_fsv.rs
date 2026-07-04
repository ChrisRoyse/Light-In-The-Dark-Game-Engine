use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::cf::{ColumnFamily, base_key, slot_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    Asymmetry, CALYX_RECORD_SCHEMA_VIOLATION, FixedClock, Lens, Modality, Panel, QuantPolicy, Slot,
    SlotId, SlotKey, SlotShape, SlotState, SlotVector, StructuredRecord, StructuredValue, VaultId,
    VaultStore,
};
use calyx_registry::{
    CommissionedEntityEmbeddingLens, CommissionedEntityEmbeddingRequest, CommissionedEntityRecord,
    IngestMicrobatchController, Registry, commission_entity_embedding_lens,
    ingest_structured_records, register_commissioned_entity_embedding, signal_kind_from_spec,
};
use serde_json::json;
use sha2::{Digest, Sha256};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const ISSUE: u64 = 1_375;
const DIM: u32 = 12;
const MATRIX_MAGIC: &[u8; 8] = b"CXENTEMB";
const MATRIX_HEADER_LEN: usize = 24;

#[test]
fn issue1375_commissioned_entity_embedding_persists_and_fails_closed_fsv() {
    let root = fsv_root();
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create issue1375 fsv root");

    let happy = happy_path(&root.join("happy"));
    let duplicate = edge_duplicate_entity_id(&root.join("edge-duplicate-id"));
    let undersized = edge_output_dim_too_small(&root.join("edge-output-dim"));
    let unknown = edge_unknown_entity_id(&root.join("edge-unknown-id"));
    let tampered = edge_tampered_artifact(&root.join("edge-tampered-artifact"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "commission_lens provenance artifact, commissioned entity matrix/vocab artifacts, Aster durable vault Base CF rows, Ledger CF rows, slot CF rows, decoded slot vectors, and loaded CxId readback",
        "happy": happy,
        "edges": {
            "duplicate_entity_id": duplicate,
            "output_dim_too_small": undersized,
            "unknown_entity_id": unknown,
            "tampered_artifact": tampered,
        },
    });
    let readback_path = root.join("issue1375-commissioned-entity-embedding-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    println!("ISSUE1375_FSV_ROOT={}", root.display());
    println!("ISSUE1375_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());

    assert_eq!(readback["happy"]["before"]["base_rows"], 0);
    assert_eq!(readback["happy"]["after"]["base_rows"], 4);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 1);
    assert_eq!(readback["happy"]["after"]["slot_rows"], 4);
    assert_eq!(readback["happy"]["after"]["signal_kind"], "learned_encoder");
    assert_eq!(
        readback["happy"]["after"]["token_vocabulary"],
        json!([
            "dialogue", "faction", "healing", "moon", "oath", "order", "quest", "relic", "shadow",
            "sun", "whisper"
        ])
    );
    assert_eq!(
        readback["edges"]["duplicate_entity_id"]["error_code"],
        "CALYX_LENS_CONFIG_INVALID"
    );
    assert_eq!(
        readback["edges"]["output_dim_too_small"]["error_code"],
        "CALYX_LENS_DIM_MISMATCH"
    );
    assert_eq!(
        readback["edges"]["unknown_entity_id"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["tampered_artifact"]["error_code"],
        "CALYX_LENS_FROZEN_VIOLATION"
    );
    assert_edge_preserved_empty_vault(&readback["edges"]["unknown_entity_id"]);
}

fn happy_path(root: &Path) -> serde_json::Value {
    fs::create_dir_all(root).unwrap();
    let artifact_dir = root.join("commissioned-artifacts");
    let before_artifact_count = file_count(&artifact_dir);
    let request = request();
    let artifact =
        commission_entity_embedding_lens(&request, &artifact_dir).expect("commission entity lens");
    let spec_path = root.join("commissioned-entity-spec.json");
    fs::write(
        &spec_path,
        serde_json::to_vec_pretty(&artifact.spec).unwrap(),
    )
    .unwrap();
    let spec_readback: calyx_registry::LensSpec =
        serde_json::from_slice(&fs::read(&spec_path).unwrap()).unwrap();
    assert_eq!(spec_readback, artifact.spec);
    assert_eq!(
        signal_kind_from_spec(&artifact.spec).as_str(),
        "learned_encoder"
    );

    let expected_vocab = expected_token_vocabulary();
    assert_eq!(artifact.token_vocabulary, expected_vocab);
    let matrix_rows = read_matrix_rows(&artifact.embeddings_file, DIM);
    let expected = expected_vectors();
    for record in project_entity_ids() {
        assert_vector_close(
            matrix_rows.get(record).unwrap(),
            expected.get(record).unwrap(),
            1.0e-6,
        );
    }
    assert!(
        dot(
            expected.get("quest.sun_relic").unwrap(),
            expected.get("faction.sun_order").unwrap()
        ) > 0.35
    );
    assert!(
        dot(
            expected.get("quest.sun_relic").unwrap(),
            expected.get("dialogue.moon_shadow").unwrap()
        ) < 0.01
    );
    assert!(
        dot(
            expected.get("dialogue.moon_shadow").unwrap(),
            expected.get("quest.moon_oath").unwrap()
        ) > 0.35
    );

    let mut registry = Registry::new();
    let lens_id = register_commissioned_entity_embedding(&mut registry, artifact.clone()).unwrap();
    assert_eq!(lens_id, artifact.lens_id);
    let reconstructed = CommissionedEntityEmbeddingLens::from_lens_spec(&artifact.spec)
        .expect("reconstruct from persisted spec");
    assert_eq!(reconstructed.id(), artifact.lens_id);

    let panel = panel_for_lens(lens_id);
    let vault = create_vault(&root.join("vault"));
    let slot_ids = vec![SlotId::new(0)];
    let before = aggregate_state(&vault, &slot_ids);
    let records = project_structured_records();
    let commit = ingest_structured_records(
        &vault,
        &panel,
        &registry,
        &records,
        &IngestMicrobatchController::default(),
        13_750,
    )
    .unwrap();
    vault.flush().unwrap();
    let after = aggregate_state(&vault, &slot_ids);
    let snapshot = vault.latest_seq();
    let persisted = project_entity_ids()
        .into_iter()
        .zip(commit.ids.iter().copied())
        .map(|(entity_id, cx_id)| {
            let base_row = vault
                .read_cf_at(snapshot, ColumnFamily::Base, &base_key(cx_id))
                .unwrap()
                .expect("base row exists");
            let loaded = vault.get(cx_id, snapshot).unwrap();
            let slot_row = vault
                .read_cf_at(
                    snapshot,
                    ColumnFamily::slot(SlotId::new(0)),
                    &slot_key(cx_id),
                )
                .unwrap()
                .expect("slot row exists");
            let decoded = encode::decode_slot_vector(&slot_row).unwrap();
            let expected_vector = expected.get(entity_id).unwrap();
            assert_eq!(loaded.slots.get(&SlotId::new(0)), Some(&decoded));
            assert_vector_close(dense_data(&decoded), expected_vector, 1.0e-6);
            json!({
                "entity_id": entity_id,
                "cx_id": cx_id.to_string(),
                "base_cf_value_sha256": sha256_hex(&base_row),
                "slot_cf_value_sha256": sha256_hex(&slot_row),
                "loaded_slot_count": loaded.slots.len(),
                "decoded_vector": dense_data(&decoded),
                "expected_vector": expected_vector,
            })
        })
        .collect::<Vec<_>>();

    json!({
        "request": {
            "name": request.name,
            "base_model": request.base_model,
            "record_count": request.records.len(),
            "output_dim": request.output_dim,
        },
        "source_of_truth": {
            "commission_artifact": artifact.commission_artifact.artifact_path,
            "embeddings_file": artifact.embeddings_file,
            "entity_vocab_file": artifact.entity_vocab_file,
            "spec_path": spec_path,
            "vault_dir": root.join("vault"),
        },
        "before": {
            "artifact_file_count": before_artifact_count,
            "base_rows": before["base_rows"],
            "ledger_rows": before["ledger_rows"],
            "slot_rows": before["slot_rows"],
        },
        "after": {
            "artifact_file_count": file_count(&artifact_dir),
            "commission_artifact_exists": artifact.commission_artifact.artifact_path.is_file(),
            "embeddings_file_sha256": file_sha256(&artifact.embeddings_file),
            "entity_vocab_sha256": file_sha256(&artifact.entity_vocab_file),
            "spec_sha256": file_sha256(&spec_path),
            "weights_sha256": hex32(&artifact.weights_sha256),
            "corpus_hash": hex32(&artifact.corpus_hash),
            "signal_kind": signal_kind_from_spec(&artifact.spec).as_str(),
            "row_count": artifact.row_count,
            "token_vocabulary": artifact.token_vocabulary,
            "base_rows": after["base_rows"],
            "ledger_rows": after["ledger_rows"],
            "slot_rows": after["slot_rows"],
            "commit_ids": commit.ids.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "ledger_payload_blake3": commit.ledger_payload_blake3,
            "persisted": persisted,
        }
    })
}

fn edge_duplicate_entity_id(root: &Path) -> serde_json::Value {
    let before = artifact_state(root);
    let mut request = request();
    request.records.push(CommissionedEntityRecord {
        entity_id: "quest.sun_relic".to_string(),
        corpus: b"duplicate quest corpus".to_vec(),
    });
    let error = commission_entity_embedding_lens(&request, root).unwrap_err();
    let after = artifact_state(root);
    json!({
        "before": before,
        "error_code": error.code,
        "error_message": error.message,
        "after": after,
    })
}

fn edge_output_dim_too_small(root: &Path) -> serde_json::Value {
    let before = artifact_state(root);
    let mut request = request();
    request.output_dim = 2;
    let error = commission_entity_embedding_lens(&request, root).unwrap_err();
    let after = artifact_state(root);
    json!({
        "before": before,
        "error_code": error.code,
        "error_message": error.message,
        "after": after,
    })
}

fn edge_unknown_entity_id(root: &Path) -> serde_json::Value {
    fs::create_dir_all(root).unwrap();
    let artifact = commission_entity_embedding_lens(&request(), &root.join("artifacts")).unwrap();
    let mut registry = Registry::new();
    let lens_id = register_commissioned_entity_embedding(&mut registry, artifact).unwrap();
    let panel = panel_for_lens(lens_id);
    let vault = create_vault(&root.join("vault"));
    let slot_ids = vec![SlotId::new(0)];
    let before = aggregate_state(&vault, &slot_ids);
    let record = StructuredRecord::new(
        "quest_binding",
        BTreeMap::from([(
            "entity_ref".to_string(),
            StructuredValue::Text("quest.unknown_relic".to_string()),
        )]),
    )
    .unwrap();
    let error = ingest_structured_records(
        &vault,
        &panel,
        &registry,
        &[record],
        &IngestMicrobatchController::default(),
        13_751,
    )
    .unwrap_err();
    vault.flush().unwrap();
    let after = aggregate_state(&vault, &slot_ids);
    json!({
        "before": before,
        "error_code": error.code,
        "error_message": error.message,
        "after": after,
    })
}

fn edge_tampered_artifact(root: &Path) -> serde_json::Value {
    fs::create_dir_all(root).unwrap();
    let artifact = commission_entity_embedding_lens(&request(), root).unwrap();
    let before = json!({
        "embeddings_file_sha256": file_sha256(&artifact.embeddings_file),
        "entity_vocab_sha256": file_sha256(&artifact.entity_vocab_file),
    });
    let mut bytes = fs::read(&artifact.embeddings_file).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    fs::write(&artifact.embeddings_file, bytes).unwrap();
    let error = CommissionedEntityEmbeddingLens::from_lens_spec(&artifact.spec).unwrap_err();
    let after = json!({
        "embeddings_file_sha256": file_sha256(&artifact.embeddings_file),
        "entity_vocab_sha256": file_sha256(&artifact.entity_vocab_file),
    });
    json!({
        "before": before,
        "error_code": error.code,
        "error_message": error.message,
        "after": after,
    })
}

fn request() -> CommissionedEntityEmbeddingRequest {
    CommissionedEntityEmbeddingRequest {
        name: "issue1375-entity-embedding".to_string(),
        base_model: "calyx-project-corpus-tfidf-v1".to_string(),
        output_dim: DIM,
        axis: Some("quest-faction-dialogue-entity-ref".to_string()),
        records: vec![
            CommissionedEntityRecord {
                entity_id: "quest.sun_relic".to_string(),
                corpus: b"sun relic healing quest".to_vec(),
            },
            CommissionedEntityRecord {
                entity_id: "faction.sun_order".to_string(),
                corpus: b"sun relic faction order".to_vec(),
            },
            CommissionedEntityRecord {
                entity_id: "dialogue.moon_shadow".to_string(),
                corpus: b"moon shadow whisper dialogue".to_vec(),
            },
            CommissionedEntityRecord {
                entity_id: "quest.moon_oath".to_string(),
                corpus: b"moon shadow oath quest".to_vec(),
            },
        ],
    }
}

fn project_structured_records() -> Vec<StructuredRecord> {
    project_entity_ids()
        .into_iter()
        .map(|entity_id| {
            StructuredRecord::new(
                "quest_binding",
                BTreeMap::from([(
                    "entity_ref".to_string(),
                    StructuredValue::Text(entity_id.to_string()),
                )]),
            )
            .unwrap()
        })
        .collect()
}

fn project_entity_ids() -> Vec<&'static str> {
    vec![
        "dialogue.moon_shadow",
        "faction.sun_order",
        "quest.moon_oath",
        "quest.sun_relic",
    ]
}

fn expected_token_vocabulary() -> Vec<String> {
    [
        "dialogue", "faction", "healing", "moon", "oath", "order", "quest", "relic", "shadow",
        "sun", "whisper",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

fn expected_vectors() -> BTreeMap<&'static str, Vec<f32>> {
    let idf_once = ((5.0_f32 / 2.0).ln()) + 1.0;
    let idf_twice = ((5.0_f32 / 3.0).ln()) + 1.0;
    BTreeMap::from([
        (
            "dialogue.moon_shadow",
            normalized(&[
                (0, idf_once),
                (3, idf_twice),
                (8, idf_twice),
                (10, idf_once),
            ]),
        ),
        (
            "faction.sun_order",
            normalized(&[(1, idf_once), (5, idf_once), (7, idf_twice), (9, idf_twice)]),
        ),
        (
            "quest.moon_oath",
            normalized(&[
                (3, idf_twice),
                (4, idf_once),
                (6, idf_twice),
                (8, idf_twice),
            ]),
        ),
        (
            "quest.sun_relic",
            normalized(&[
                (2, idf_once),
                (6, idf_twice),
                (7, idf_twice),
                (9, idf_twice),
            ]),
        ),
    ])
}

fn normalized(entries: &[(usize, f32)]) -> Vec<f32> {
    let mut data = vec![0.0_f32; DIM as usize];
    for (index, value) in entries {
        data[*index] = *value;
    }
    let norm = data.iter().map(|value| value * value).sum::<f32>().sqrt();
    for value in &mut data {
        *value /= norm;
    }
    data
}

fn panel_for_lens(lens_id: calyx_core::LensId) -> Panel {
    let slot_id = SlotId::new(0);
    Panel {
        version: 13_750,
        slots: vec![Slot {
            slot_id,
            slot_key: SlotKey::new(slot_id, "issue1375.quest.entity_ref.text_embedding"),
            lens_id,
            shape: SlotShape::Dense(DIM),
            modality: Modality::Text,
            asymmetry: Asymmetry::None,
            quant: QuantPolicy::turboquant_default(),
            resource: Default::default(),
            axis: Some("quest-faction-dialogue-entity-ref".to_string()),
            retrieval_only: false,
            excluded_from_dedup: false,
            bits_about: Default::default(),
            state: SlotState::Active,
            added_at_panel_version: 13_750,
        }],
        created_at: 13_750,
        kernel_ref: None,
        guard_ref: None,
    }
}

fn create_vault(vault_dir: &Path) -> AsterVault<FixedClock> {
    let _ = fs::remove_dir_all(vault_dir);
    AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue1375-commissioned-entity-embedding".to_vec(),
        VaultOptions::default(),
        FixedClock::new(13_750),
    )
    .unwrap()
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn aggregate_state(vault: &AsterVault<FixedClock>, slots: &[SlotId]) -> serde_json::Value {
    let snapshot = vault.latest_seq();
    json!({
        "latest_seq": snapshot,
        "base_rows": vault.scan_cf_at(snapshot, ColumnFamily::Base).unwrap().len(),
        "ledger_rows": vault.scan_cf_at(snapshot, ColumnFamily::Ledger).unwrap().len(),
        "slot_rows": slots.iter().map(|slot| {
            vault.scan_cf_at(snapshot, ColumnFamily::slot(*slot)).unwrap().len()
        }).sum::<usize>(),
    })
}

fn artifact_state(root: &Path) -> serde_json::Value {
    json!({
        "root": root.display().to_string(),
        "exists": root.exists(),
        "file_count": file_count(root),
    })
}

fn file_count(root: &Path) -> usize {
    if !root.exists() {
        return 0;
    }
    let mut count = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(path) = stack.pop() {
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            let file_type = entry.file_type().unwrap();
            if file_type.is_file() {
                count += 1;
            } else if file_type.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    count
}

fn read_matrix_rows(path: &Path, dim: u32) -> BTreeMap<String, Vec<f32>> {
    let bytes = fs::read(path).unwrap();
    assert!(bytes.len() >= MATRIX_HEADER_LEN);
    assert_eq!(&bytes[..8], MATRIX_MAGIC);
    let rows = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    assert_eq!(dim, u32::from_le_bytes(bytes[12..16].try_into().unwrap()));
    assert_eq!(bytes[16], 3);
    let expected_len = MATRIX_HEADER_LEN + rows as usize * dim as usize * 4;
    assert_eq!(bytes.len(), expected_len);
    project_entity_ids()
        .into_iter()
        .enumerate()
        .map(|(row, entity_id)| {
            let start = MATRIX_HEADER_LEN + row * dim as usize * 4;
            let data = (0..dim as usize)
                .map(|index| {
                    let pos = start + index * 4;
                    f32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap())
                })
                .collect::<Vec<_>>();
            (entity_id.to_string(), data)
        })
        .collect()
}

fn dense_data(vector: &SlotVector) -> &[f32] {
    match vector {
        SlotVector::Dense { data, .. } => data,
        other => panic!("expected dense vector, got {other:?}"),
    }
}

fn assert_vector_close(actual: &[f32], expected: &[f32], tolerance: f32) {
    assert_eq!(actual.len(), expected.len());
    for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        assert!(
            (*actual - *expected).abs() <= tolerance,
            "vector index {index}: actual {actual} expected {expected}"
        );
    }
}

fn dot(left: &[f32], right: &[f32]) -> f32 {
    left.iter().zip(right).map(|(a, b)| a * b).sum()
}

fn assert_edge_preserved_empty_vault(edge: &serde_json::Value) {
    assert_eq!(edge["before"]["base_rows"], 0);
    assert_eq!(edge["after"]["base_rows"], 0);
    assert_eq!(edge["before"]["ledger_rows"], 0);
    assert_eq!(edge["after"]["ledger_rows"], 0);
    assert_eq!(edge["before"]["slot_rows"], 0);
    assert_eq!(edge["after"]["slot_rows"], 0);
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1375_commissioned_entity_embedding")
        .join(format!(
            "{}-{}",
            process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ))
}

fn file_sha256(path: &Path) -> String {
    sha256_hex(&fs::read(path).unwrap())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    hex32(&digest)
}

fn hex32(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
