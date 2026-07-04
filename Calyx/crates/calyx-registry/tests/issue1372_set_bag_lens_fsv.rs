use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use calyx_aster::cf::{ColumnFamily, base_key, slot_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CxFlags, FixedClock, LedgerRef, Lens, Modality, SlotId,
    SlotShape, SlotVector, SparseEntry, StructuredRecord, StructuredValue, VaultId, VaultStore,
    structured_input_ref, structured_metadata,
};
use calyx_registry::{
    AlgorithmicPanelLens, PanelLensRuntime, PanelSlotSpec, PanelTemplate, Registry, SetBagLens,
    materialize_panel_template,
};
use serde_json::json;
use ulid::Ulid;

const PANEL_VERSION: u32 = 1_372;
const VAULT_SALT: &[u8] = b"issue-1372-set-bag-lens";
const SEPARATOR: &str = "|";

#[test]
fn issue1372_set_bag_lens_persists_deterministic_slots() {
    let dir = fsv_dir("issue1372_set_bag_lens");
    fs::create_dir_all(&dir).unwrap();
    let vault_id = VaultId::from_ulid(Ulid::from_bytes([0x72; 16]));
    let vault = AsterVault::new_durable_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        VaultOptions::default(),
        FixedClock::new(1_372_000),
    )
    .unwrap();

    let input = sample_record("fire|rare|fire", "sword").to_input().unwrap();
    let lens = SetBagLens::new("item_set_bag", ["tags", "loot"], vocabulary(), SEPARATOR).unwrap();
    assert_eq!(lens.fields(), ["tags", "loot"]);
    assert_eq!(lens.vocabulary(), vocabulary().as_slice());
    let expected = vec![
        SparseEntry { idx: 0, val: 1.0 },
        SparseEntry { idx: 1, val: 1.0 },
        SparseEntry { idx: 3, val: 1.0 },
    ];
    let contract = lens.contract().clone();
    let mut registry = Registry::new();
    let lens_id = registry.register_frozen(lens, contract).unwrap();
    let vector = registry.measure(lens_id, &input).unwrap();
    assert_sparse(&vector, 4, &expected);
    let second = registry.measure(lens_id, &input).unwrap();
    assert_eq!(vector, second);

    let materialized = materialize_panel_template(&set_bag_panel(), 1_372_010).unwrap();
    assert_eq!(materialized.registered_lenses_added, 1);
    assert_eq!(materialized.panel.slots[0].shape, SlotShape::Sparse(4));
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
    metadata.insert("schema.catalog_issue".to_string(), "1372".to_string());
    metadata.insert("set_bag.fields".to_string(), "tags,loot".to_string());
    let stored_id = vault
        .put(calyx_core::Constellation {
            cx_id,
            vault_id,
            panel_version: PANEL_VERSION,
            created_at: 1_372_001,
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
        .expect("set bag Base CF row");
    let decoded = encode::decode_constellation_base(&base_row).unwrap();
    assert_eq!(decoded.cx_id, cx_id);
    let slot_row = vault
        .read_cf_at(
            vault.latest_seq(),
            ColumnFamily::slot(SlotId::new(0)),
            &slot_key(cx_id),
        )
        .unwrap()
        .expect("set bag Slot CF row");
    let slot_vector = encode::decode_slot_vector(&slot_row).unwrap();
    assert_sparse(&slot_vector, 4, &expected);

    let edge_before = counts(&vault);
    let edges = edge_cases();
    assert_eq!(counts(&vault), edge_before);
    let report = json!({
        "issue": 1372,
        "source_of_truth": "Aster durable vault Base CF, Slot CF, and Ledger CF; registered calyx-registry set bag lens",
        "vault_dir": dir.display().to_string(),
        "registered_lens_id": lens_id.to_string(),
        "panel_materialized_lens_id": panel_lens_id.to_string(),
        "fields_actual": ["tags", "loot"],
        "fields_expected": ["tags", "loot"],
        "vocabulary": vocabulary(),
        "separator": SEPARATOR,
        "base_rows_actual": after.0,
        "base_rows_expected": before.0 + 1,
        "ledger_rows_actual": after.1,
        "ledger_rows_expected": before.1 + 1,
        "cx_id_first": cx_id.to_string(),
        "cx_id_second": cx_id_again.to_string(),
        "slot_values_actual": sparse_json(&slot_vector),
        "slot_values_expected": sparse_entries_json(&expected),
        "base_cf_key_hex": hex(&key),
        "base_cf_value_blake3": hex(blake3::hash(&base_row).as_bytes()),
        "slot_cf_value_blake3": hex(blake3::hash(&slot_row).as_bytes()),
        "edges": edges,
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}

fn set_bag_panel() -> PanelTemplate {
    PanelTemplate {
        name: "issue1372-set-bag-panel".to_string(),
        slots: vec![PanelSlotSpec::content(
            "item_set_bag",
            PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::SetBag {
                    fields: vec!["tags".to_string(), "loot".to_string()],
                    vocabulary: vocabulary(),
                    separator: SEPARATOR.to_string(),
                },
            },
            SlotShape::Sparse(4),
            Modality::Structured,
        )],
    }
}

fn vocabulary() -> Vec<String> {
    ["fire", "rare", "ice", "sword"]
        .into_iter()
        .map(str::to_string)
        .collect()
}

fn edge_cases() -> Vec<serde_json::Value> {
    let lens =
        || SetBagLens::new("edge_set_bag", ["tags", "loot"], vocabulary(), SEPARATOR).unwrap();
    let missing = lens()
        .measure(&missing_record().to_input().unwrap())
        .unwrap_err();
    let unknown = lens()
        .measure(&sample_record("fire|legendary", "sword").to_input().unwrap())
        .unwrap_err();
    let empty_member = lens()
        .measure(&sample_record("fire||rare", "sword").to_input().unwrap())
        .unwrap_err();
    let bad_type = lens()
        .measure(&bad_type_record().to_input().unwrap())
        .unwrap_err();
    let empty_set = lens()
        .measure(&sample_record("", "").to_input().unwrap())
        .unwrap();
    let duplicate_vocab =
        SetBagLens::new("duplicate_vocab", ["tags"], ["fire", "fire"], SEPARATOR).unwrap_err();
    let empty_separator =
        SetBagLens::new("empty_separator", ["tags"], vocabulary(), "").unwrap_err();
    assert_eq!(missing.code, CALYX_RECORD_SCHEMA_VIOLATION);
    assert_eq!(unknown.code, CALYX_RECORD_SCHEMA_VIOLATION);
    assert_eq!(empty_member.code, CALYX_RECORD_SCHEMA_VIOLATION);
    assert_eq!(bad_type.code, CALYX_RECORD_SCHEMA_VIOLATION);
    vec![
        edge("missing_field", &missing),
        edge("unknown_member", &unknown),
        edge("empty_member", &empty_member),
        edge("bad_value_type", &bad_type),
        json!({"name": "empty_set", "actual": sparse_json(&empty_set), "expected": []}),
        edge("duplicate_vocab", &duplicate_vocab),
        edge("empty_separator", &empty_separator),
    ]
}

fn edge(name: &str, error: &calyx_core::CalyxError) -> serde_json::Value {
    json!({"name": name, "actual_code": error.code, "message": error.message})
}

fn sample_record(tags: &str, loot: &str) -> StructuredRecord {
    StructuredRecord::new(
        "engine.item",
        BTreeMap::from([
            ("tags".to_string(), StructuredValue::Text(tags.to_string())),
            ("loot".to_string(), StructuredValue::Text(loot.to_string())),
        ]),
    )
    .unwrap()
}

fn missing_record() -> StructuredRecord {
    StructuredRecord::new(
        "engine.item",
        BTreeMap::from([(
            "tags".to_string(),
            StructuredValue::Text("fire".to_string()),
        )]),
    )
    .unwrap()
}

fn bad_type_record() -> StructuredRecord {
    StructuredRecord::new(
        "engine.item",
        BTreeMap::from([
            (
                "tags".to_string(),
                StructuredValue::Text("fire".to_string()),
            ),
            ("loot".to_string(), StructuredValue::F64(1.0)),
        ]),
    )
    .unwrap()
}

fn assert_sparse(vector: &SlotVector, expected_dim: u32, expected: &[SparseEntry]) {
    match vector {
        SlotVector::Sparse { dim, entries } => {
            assert_eq!(*dim, expected_dim);
            assert_eq!(entries, expected);
        }
        other => panic!("expected sparse vector, got {other:?}"),
    }
}

fn sparse_json(vector: &SlotVector) -> Vec<serde_json::Value> {
    match vector {
        SlotVector::Sparse { entries, .. } => sparse_entries_json(entries),
        other => panic!("expected sparse vector, got {other:?}"),
    }
}

fn sparse_entries_json(entries: &[SparseEntry]) -> Vec<serde_json::Value> {
    entries
        .iter()
        .map(|entry| json!({"idx": entry.idx, "val": entry.val}))
        .collect()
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
