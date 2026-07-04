use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use calyx_aster::cf::{ColumnFamily, base_key, slot_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CxFlags, FixedClock, LedgerRef, Lens, Modality, SlotId,
    SlotShape, SlotVector, StructuredRecord, StructuredValue, VaultId, VaultStore,
    structured_input_ref, structured_metadata,
};
use calyx_registry::{
    AlgorithmicPanelLens, PanelLensRuntime, PanelSlotSpec, PanelTemplate, ReferenceGraphEdge,
    ReferenceGraphLens, Registry, materialize_panel_template,
};
use serde_json::json;
use ulid::Ulid;

const PANEL_VERSION: u32 = 1_371;
const VAULT_SALT: &[u8] = b"issue-1371-reference-graph-lens";

#[test]
fn issue1371_reference_graph_lens_persists_deterministic_slots() {
    let dir = fsv_dir("issue1371_reference_graph_lens");
    fs::create_dir_all(&dir).unwrap();
    let vault_id = VaultId::from_ulid(Ulid::from_bytes([0x71; 16]));
    let vault = AsterVault::new_durable_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        VaultOptions::default(),
        FixedClock::new(1_371_000),
    )
    .unwrap();

    let input = sample_record("B", "C").to_input().unwrap();
    let lens = ReferenceGraphLens::new(
        "ability_reference_graph",
        "entity_id",
        ["requires"],
        graph_edges(),
    )
    .unwrap();
    assert_eq!(lens.entity_field(), "entity_id");
    assert_eq!(lens.relation_fields(), ["requires"]);
    let expected = vec![1.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0, 1.0 / 3.0];
    assert_dense_values(&lens.signature_for_entity("B").unwrap(), &expected);
    let contract = lens.contract().clone();
    let mut registry = Registry::new();
    let lens_id = registry.register_frozen(lens, contract).unwrap();
    let vector = registry.measure(lens_id, &input).unwrap();
    assert_dense(&vector, &expected);
    let second = registry.measure(lens_id, &input).unwrap();
    assert_eq!(vector, second);

    let materialized = materialize_panel_template(&reference_graph_panel(), 1_371_010).unwrap();
    assert_eq!(materialized.registered_lenses_added, 1);
    assert_eq!(materialized.panel.slots[0].shape, SlotShape::Dense(4));
    let panel_lens_id = materialized.panel.slots[0].lens_id;
    let panel_vector = materialized
        .registry
        .measure(panel_lens_id, &input)
        .unwrap();
    assert_eq!(panel_vector, vector);

    let before = counts(&vault);
    let cx_id = vault.cx_id_for_input(&input.bytes, PANEL_VERSION);
    let cx_id_again = vault.cx_id_for_input(&input.bytes, PANEL_VERSION);
    assert_eq!(cx_id, cx_id_again);
    let mut metadata = structured_metadata(&input).unwrap();
    metadata.insert("schema.catalog_issue".to_string(), "1371".to_string());
    metadata.insert(
        "reference_graph.entity_field".to_string(),
        "entity_id".to_string(),
    );
    metadata.insert(
        "reference_graph.relation_fields".to_string(),
        "requires".to_string(),
    );
    let stored_id = vault
        .put(calyx_core::Constellation {
            cx_id,
            vault_id,
            panel_version: PANEL_VERSION,
            created_at: 1_371_001,
            input_ref: structured_input_ref(&input).unwrap(),
            modality: Modality::Structured,
            slots: BTreeMap::from([(SlotId::new(0), vector)]),
            scalars: BTreeMap::new(),
            metadata,
            anchors: Vec::new(),
            provenance: LedgerRef {
                seq: 0,
                hash: [0; 32],
            },
            flags: CxFlags::default(),
        })
        .unwrap();
    vault.flush().unwrap();
    let after = counts(&vault);
    assert_eq!(after, (before.0 + 1, before.1 + 1));

    let key = base_key(stored_id);
    let base_row = vault
        .read_cf_at(vault.latest_seq(), ColumnFamily::Base, &key)
        .unwrap()
        .expect("reference graph Base CF row");
    let decoded = encode::decode_constellation_base(&base_row).unwrap();
    assert_eq!(decoded.cx_id, cx_id);
    let slot_row = vault
        .read_cf_at(
            vault.latest_seq(),
            ColumnFamily::slot(SlotId::new(0)),
            &slot_key(cx_id),
        )
        .unwrap()
        .expect("reference graph Slot CF row");
    let slot_vector = encode::decode_slot_vector(&slot_row).unwrap();
    assert_dense(&slot_vector, &expected);

    let edge_before = counts(&vault);
    let edges = edge_cases();
    assert_eq!(counts(&vault), edge_before);
    let report = json!({
        "issue": 1371,
        "source_of_truth": "Aster durable vault Base CF, Slot CF, and Ledger CF; registered calyx-registry reference graph lens using calyx-paths/mincut graph primitives",
        "vault_dir": dir.display().to_string(),
        "registered_lens_id": lens_id.to_string(),
        "panel_materialized_lens_id": panel_lens_id.to_string(),
        "graph_edges": ["A->B", "B->C", "C->D"],
        "entity_actual": "B",
        "relation_actual": "B->C",
        "signature_fields": ["out_degree_norm", "in_degree_norm", "adjacent_norm", "betweenness"],
        "base_rows_actual": after.0,
        "base_rows_expected": before.0 + 1,
        "ledger_rows_actual": after.1,
        "ledger_rows_expected": before.1 + 1,
        "cx_id_first": cx_id.to_string(),
        "cx_id_second": cx_id_again.to_string(),
        "slot_values_actual": dense_values(&slot_vector),
        "slot_values_expected": expected,
        "base_cf_key_hex": hex(&key),
        "base_cf_value_blake3": hex(blake3::hash(&base_row).as_bytes()),
        "slot_cf_value_blake3": hex(blake3::hash(&slot_row).as_bytes()),
        "edges": edges,
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}

fn reference_graph_panel() -> PanelTemplate {
    PanelTemplate {
        name: "issue1371-reference-graph-panel".to_string(),
        slots: vec![PanelSlotSpec::content(
            "ability_reference_graph",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::ReferenceGraph {
                    entity_field: "entity_id".to_string(),
                    relation_fields: vec!["requires".to_string()],
                    edges: graph_edges(),
                },
            },
            SlotShape::Dense(4),
            Modality::Structured,
        )],
    }
}

fn graph_edges() -> Vec<ReferenceGraphEdge> {
    vec![
        ReferenceGraphEdge {
            src: "A".to_string(),
            dst: "B".to_string(),
            weight: 1.0,
        },
        ReferenceGraphEdge {
            src: "B".to_string(),
            dst: "C".to_string(),
            weight: 1.0,
        },
        ReferenceGraphEdge {
            src: "C".to_string(),
            dst: "D".to_string(),
            weight: 1.0,
        },
    ]
}

fn edge_cases() -> Vec<serde_json::Value> {
    let lens = || {
        ReferenceGraphLens::new(
            "edge_reference_graph",
            "entity_id",
            ["requires"],
            graph_edges(),
        )
        .unwrap()
    };
    let missing_entity = lens()
        .measure(&missing_entity_record().to_input().unwrap())
        .unwrap_err();
    let unknown_entity = lens()
        .measure(&sample_record("Z", "C").to_input().unwrap())
        .unwrap_err();
    let missing_relation = lens()
        .measure(&missing_relation_record().to_input().unwrap())
        .unwrap_err();
    let unknown_target = lens()
        .measure(&sample_record("B", "Z").to_input().unwrap())
        .unwrap_err();
    let relation_not_in_graph = lens()
        .measure(&sample_record("B", "A").to_input().unwrap())
        .unwrap_err();
    let bad_type = lens()
        .measure(&bad_type_record().to_input().unwrap())
        .unwrap_err();
    let empty_edges =
        ReferenceGraphLens::new("empty_edges", "entity_id", ["requires"], Vec::new()).unwrap_err();
    assert_eq!(missing_entity.code, CALYX_RECORD_SCHEMA_VIOLATION);
    assert_eq!(unknown_entity.code, CALYX_RECORD_SCHEMA_VIOLATION);
    assert_eq!(missing_relation.code, CALYX_RECORD_SCHEMA_VIOLATION);
    assert_eq!(unknown_target.code, CALYX_RECORD_SCHEMA_VIOLATION);
    assert_eq!(relation_not_in_graph.code, CALYX_RECORD_SCHEMA_VIOLATION);
    assert_eq!(bad_type.code, CALYX_RECORD_SCHEMA_VIOLATION);
    vec![
        edge("missing_entity_field", &missing_entity),
        edge("unknown_entity", &unknown_entity),
        edge("missing_relation_field", &missing_relation),
        edge("unknown_relation_target", &unknown_target),
        edge("relation_not_in_graph", &relation_not_in_graph),
        edge("bad_value_type", &bad_type),
        edge("empty_edges", &empty_edges),
    ]
}

fn edge(name: &str, error: &calyx_core::CalyxError) -> serde_json::Value {
    json!({"name": name, "actual_code": error.code, "message": error.message})
}

fn sample_record(entity: &str, requires: &str) -> StructuredRecord {
    StructuredRecord::new(
        "engine.ability",
        BTreeMap::from([
            (
                "entity_id".to_string(),
                StructuredValue::Text(entity.to_string()),
            ),
            (
                "requires".to_string(),
                StructuredValue::Text(requires.to_string()),
            ),
        ]),
    )
    .unwrap()
}

fn missing_entity_record() -> StructuredRecord {
    StructuredRecord::new(
        "engine.ability",
        BTreeMap::from([(
            "requires".to_string(),
            StructuredValue::Text("C".to_string()),
        )]),
    )
    .unwrap()
}

fn missing_relation_record() -> StructuredRecord {
    StructuredRecord::new(
        "engine.ability",
        BTreeMap::from([(
            "entity_id".to_string(),
            StructuredValue::Text("B".to_string()),
        )]),
    )
    .unwrap()
}

fn bad_type_record() -> StructuredRecord {
    StructuredRecord::new(
        "engine.ability",
        BTreeMap::from([
            (
                "entity_id".to_string(),
                StructuredValue::Text("B".to_string()),
            ),
            ("requires".to_string(), StructuredValue::F64(1.0)),
        ]),
    )
    .unwrap()
}

fn assert_dense(vector: &SlotVector, expected: &[f32]) {
    assert_dense_values(&dense_values(vector), expected);
}

fn assert_dense_values(actual: &[f32], expected: &[f32]) {
    assert_eq!(actual.len(), expected.len());
    for (actual, expected) in actual.iter().zip(expected) {
        assert!(
            (actual - expected).abs() <= 1.0e-6,
            "{actual} != {expected}"
        );
    }
}

fn dense_values(vector: &SlotVector) -> Vec<f32> {
    match vector {
        SlotVector::Dense { dim, data } if *dim as usize == data.len() => data.clone(),
        other => panic!("expected dense vector, got {other:?}"),
    }
}

fn counts(vault: &AsterVault<FixedClock>) -> (usize, usize) {
    let snapshot = vault.latest_seq();
    (
        vault
            .scan_cf_at(snapshot, ColumnFamily::Base)
            .unwrap()
            .len(),
        vault
            .scan_cf_at(snapshot, ColumnFamily::Ledger)
            .unwrap()
            .len(),
    )
}

fn fsv_dir(name: &str) -> PathBuf {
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
