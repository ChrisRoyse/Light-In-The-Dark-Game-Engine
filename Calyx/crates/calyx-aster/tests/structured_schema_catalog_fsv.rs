use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use calyx_aster::cf::{ColumnFamily, base_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, Constellation, CxFlags,
    ENGINE_STRUCTURED_SCHEMA_REQUIRED_SOURCE_PATHS, FixedClock, LedgerRef, Modality, SlotId,
    SlotVector, StructuredEntitySchema, StructuredFieldLensMetadata, StructuredFieldSchema,
    StructuredFieldTag, StructuredSchemaCatalog, VaultId, VaultStore,
    engine_structured_schema_catalog, structured_input_ref, structured_metadata,
};
use serde_json::json;
use ulid::Ulid;

const PANEL_VERSION: u32 = 1_352;
const VAULT_SALT: &[u8] = b"issue-1352-schema-catalog";
const EDGE_SOURCE: &[&str] = &["edge/source.rs"];
const EDGE_FIELD: &[StructuredFieldSchema] = &[StructuredFieldSchema {
    name: "id",
    tag: StructuredFieldTag::Text,
    required: true,
    meaning: "edge id",
    lens_metadata: StructuredFieldLensMetadata::None,
}];
const EMPTY_FIELD: &[StructuredFieldSchema] = &[StructuredFieldSchema {
    name: "",
    tag: StructuredFieldTag::Text,
    required: true,
    meaning: "bad",
    lens_metadata: StructuredFieldLensMetadata::None,
}];

#[test]
fn issue1352_engine_structured_schema_catalog_persists_to_aster() {
    let dir = fsv_dir("issue1352_structured_schema_catalog");
    fs::create_dir_all(&dir).unwrap();
    let vault_id = VaultId::from_ulid(Ulid::from_bytes([0x52; 16]));
    let vault = AsterVault::new_durable_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        VaultOptions::default(),
        FixedClock::new(1_352_000),
    )
    .unwrap();

    let before = aggregate_state(&vault);
    let catalog = engine_structured_schema_catalog();
    catalog.validate().unwrap();
    let missing_source_files = missing_source_files(&catalog);
    assert!(missing_source_files.is_empty(), "{missing_source_files:?}");

    let mut stored = Vec::new();
    for (index, record) in catalog.to_structured_records().unwrap().iter().enumerate() {
        let input = record.to_input().unwrap();
        let cx_id = vault.cx_id_for_input(&input.bytes, PANEL_VERSION);
        let mut metadata = structured_metadata(&input).unwrap();
        metadata.insert("schema.entity_type".to_string(), record.entity_type.clone());
        metadata.insert("schema.catalog_issue".to_string(), "1352".to_string());
        let constellation = Constellation {
            cx_id,
            vault_id,
            panel_version: PANEL_VERSION,
            created_at: 1_352_001 + index as u64,
            input_ref: structured_input_ref(&input).unwrap(),
            modality: Modality::Structured,
            slots: BTreeMap::from([(
                SlotId::new(0),
                SlotVector::Dense {
                    dim: 2,
                    data: vec![index as f32, input.bytes.len() as f32],
                },
            )]),
            scalars: BTreeMap::from([("catalog_record_index".to_string(), index as f64)]),
            metadata,
            anchors: Vec::new(),
            provenance: LedgerRef {
                seq: 0,
                hash: [0; 32],
            },
            flags: CxFlags::default(),
        };
        let stored_id = vault.put(constellation).unwrap();
        stored.push((stored_id, input.bytes.len(), record.entity_type.clone()));
    }
    vault.flush().unwrap();

    let after_happy = aggregate_state(&vault);
    assert_eq!(after_happy.base_rows, before.base_rows + stored.len());
    assert_eq!(after_happy.ledger_rows, before.ledger_rows + stored.len());

    let first = stored.first().unwrap();
    let base_key = base_key(first.0);
    let base_row = vault
        .read_cf_at(vault.latest_seq(), ColumnFamily::Base, &base_key)
        .unwrap()
        .expect("schema catalog Base CF row");
    let decoded = encode::decode_constellation_base(&base_row).unwrap();
    assert_eq!(decoded.modality, Modality::Structured);
    assert_eq!(decoded.metadata["schema.entity_type"], first.2);

    let edge_before = aggregate_state(&vault);
    let edges = edge_cases();
    let edge_after = aggregate_state(&vault);
    assert_eq!(edge_after, edge_before);

    let report_path = dir.join("issue1352-structured-schema-catalog-readback.json");
    let report = json!({
        "issue": 1352,
        "source_of_truth": "Aster durable vault Base CF, Ledger CF, and repo source path readbacks",
        "vault_dir": dir.display().to_string(),
        "before": before,
        "after_happy": after_happy,
        "after_edges": edge_after,
        "catalog_version": catalog.version,
        "domain_count": catalog.domain_count(),
        "entity_count": catalog.entities.len(),
        "field_count": catalog.total_field_count(),
        "source_path_count": catalog.covered_source_paths().len(),
        "required_source_path_count": ENGINE_STRUCTURED_SCHEMA_REQUIRED_SOURCE_PATHS.len(),
        "missing_source_files": missing_source_files,
        "first_base_cf_key_hex": hex(&base_key),
        "first_base_cf_value_blake3": hex(blake3::hash(&base_row).as_bytes()),
        "first_decoded_entity_type": decoded.metadata["schema.entity_type"],
        "first_decoded_modality": format!("{:?}", decoded.modality),
        "edges": edges,
    });
    fs::write(&report_path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    println!("ISSUE1352_FSV_ROOT={}", dir.display());
    println!("ISSUE1352_READBACK={}", report_path.display());
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
struct AggregateState {
    base_rows: usize,
    ledger_rows: usize,
}

fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        base_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Base)
            .unwrap()
            .len(),
        ledger_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Ledger)
            .unwrap()
            .len(),
    }
}

fn edge_cases() -> Vec<serde_json::Value> {
    vec![
        edge("empty_catalog", empty_catalog()),
        edge("duplicate_entity", duplicate_entity()),
        edge("missing_required_coverage", missing_required_coverage()),
        edge("empty_field_name", empty_field_name()),
    ]
}

fn edge(name: &str, result: calyx_core::Result<()>) -> serde_json::Value {
    let error = result.unwrap_err();
    assert_eq!(error.code, CALYX_RECORD_SCHEMA_VIOLATION);
    json!({
        "name": name,
        "actual_code": error.code,
        "message": error.message,
    })
}

fn empty_catalog() -> calyx_core::Result<()> {
    StructuredSchemaCatalog {
        version: 1,
        entities: Vec::new(),
    }
    .validate()
}

fn duplicate_entity() -> calyx_core::Result<()> {
    StructuredSchemaCatalog {
        version: 1,
        entities: vec![
            edge_entity("object", "duplicate", EDGE_SOURCE, EDGE_FIELD),
            edge_entity("object", "duplicate", EDGE_SOURCE, EDGE_FIELD),
        ],
    }
    .validate()
}

fn missing_required_coverage() -> calyx_core::Result<()> {
    StructuredSchemaCatalog {
        version: 1,
        entities: vec![edge_entity("object", "partial", EDGE_SOURCE, EDGE_FIELD)],
    }
    .validate()
}

fn empty_field_name() -> calyx_core::Result<()> {
    StructuredSchemaCatalog {
        version: 1,
        entities: vec![edge_entity("object", "bad_field", EDGE_SOURCE, EMPTY_FIELD)],
    }
    .validate()
}

fn edge_entity(
    domain: &'static str,
    entity_type: &'static str,
    current_sources: &'static [&'static str],
    fields: &'static [StructuredFieldSchema],
) -> StructuredEntitySchema {
    StructuredEntitySchema {
        domain,
        entity_type,
        current_sources,
        fields,
        lens_metadata: &[],
    }
}

fn missing_source_files(catalog: &StructuredSchemaCatalog) -> Vec<String> {
    let root = repo_root();
    catalog
        .covered_source_paths()
        .into_iter()
        .filter(|path| !root.join(path).is_file())
        .map(str::to_string)
        .collect()
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("repo root")
        .to_path_buf()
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
