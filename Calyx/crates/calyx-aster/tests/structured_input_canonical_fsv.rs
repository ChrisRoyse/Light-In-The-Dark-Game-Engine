use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use calyx_aster::cf::{ColumnFamily, base_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, Constellation, CxFlags, FixedClock, LedgerRef, Modality,
    STRUCTURED_METADATA_BLAKE3, STRUCTURED_METADATA_BYTES_LEN, SlotVector, StructuredRecord,
    StructuredValue, VaultId, VaultStore, structured_input, structured_input_ref,
    structured_metadata,
};
use serde_json::json;
use ulid::Ulid;

const PANEL_VERSION: u32 = 7;
const VAULT_SALT: &[u8] = b"issue-1351-structured-salt";
const EXPECTED_HAPPY_HEX: &str = concat!(
    "435853545243303101",
    "000000000000000967616d655f756e6974",
    "0000000000000004",
    "000000000000000763616e5f666c790100",
    "00000000000000046869747303000000000000002a",
    "00000000000000046e616d65050000000000000007536b7953616765",
    "00000000000000057370656564043ff8000000000000"
);
const EXPECTED_EMPTY_HEX: &str =
    "4358535452433031010000000000000009656d7074795f726f770000000000000000";
const EXPECTED_NULL_BYTES_HEX: &str = concat!(
    "435853545243303101",
    "00000000000000086172746966616374",
    "0000000000000002",
    "0000000000000004626c6f620600000000000000030001ff",
    "00000000000000086f7074696f6e616c00"
);
const EXPECTED_NEGATIVE_ZERO_HEX: &str = concat!(
    "435853545243303101",
    "00000000000000046d617468",
    "0000000000000001",
    "00000000000000047a65726f040000000000000000"
);

#[test]
fn structured_input_bytes_are_content_addressed_and_persisted_in_aster() {
    let dir = unique_dir("issue1351_structured_input");
    fs::create_dir_all(&dir).unwrap();
    let vault_id = VaultId::from_ulid(Ulid::from_bytes([0x51; 16]));
    let vault = AsterVault::new_durable_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        VaultOptions::default(),
        FixedClock::new(1_351_000),
    )
    .unwrap();

    let record = happy_record();
    let input = structured_input(&record).unwrap();
    let cx_id = vault.cx_id_for_input(&input.bytes, PANEL_VERSION);
    let expected_input_hash = *blake3::hash(&input.bytes).as_bytes();
    let metadata = structured_metadata(&input).unwrap();
    let cx = Constellation {
        cx_id,
        vault_id,
        panel_version: PANEL_VERSION,
        created_at: 1_351_001,
        input_ref: structured_input_ref(&input).unwrap(),
        modality: Modality::Structured,
        slots: BTreeMap::from([(
            calyx_core::SlotId::new(0),
            SlotVector::Dense {
                dim: 1,
                data: vec![input.bytes.len() as f32],
            },
        )]),
        scalars: BTreeMap::from([("canonical_bytes_len".to_string(), input.bytes.len() as f64)]),
        metadata,
        anchors: Vec::new(),
        provenance: LedgerRef {
            seq: 0,
            hash: [0; 32],
        },
        flags: CxFlags::default(),
    };
    let stored_id = vault.put(cx).unwrap();
    vault.flush().unwrap();

    let base_key = base_key(stored_id);
    let base_row = vault
        .read_cf_at(vault.latest_seq(), ColumnFamily::Base, &base_key)
        .unwrap()
        .expect("base CF row");
    let decoded = encode::decode_constellation_base(&base_row).unwrap();
    let ledger_rows = vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Ledger)
        .unwrap();

    assert_eq!(hex(&input.bytes), EXPECTED_HAPPY_HEX);
    assert_eq!(stored_id, record.cx_id(PANEL_VERSION, VAULT_SALT).unwrap());
    assert_eq!(decoded.cx_id, stored_id);
    assert_eq!(decoded.modality, Modality::Structured);
    assert_eq!(decoded.input_ref.hash, expected_input_hash);
    assert_eq!(
        decoded.metadata[STRUCTURED_METADATA_BYTES_LEN],
        input.bytes.len().to_string()
    );
    assert_eq!(
        decoded.metadata[STRUCTURED_METADATA_BLAKE3],
        hex(&expected_input_hash)
    );
    assert_eq!(ledger_rows.len(), 1);
    assert_eq!(edge_empty_hex(), EXPECTED_EMPTY_HEX);
    assert_eq!(edge_null_bytes_hex(), EXPECTED_NULL_BYTES_HEX);
    assert_eq!(edge_negative_zero_hex(), EXPECTED_NEGATIVE_ZERO_HEX);
    assert_eq!(
        edge_nan_error(),
        CALYX_RECORD_SCHEMA_VIOLATION,
        "non-finite float must fail closed"
    );

    println!(
        "{}",
        json!({
            "issue": 1351,
            "vault_dir": dir.display().to_string(),
            "happy_expected_hex": EXPECTED_HAPPY_HEX,
            "happy_actual_hex": hex(&input.bytes),
            "cx_id_expected": record.cx_id(PANEL_VERSION, VAULT_SALT).unwrap().to_string(),
            "cx_id_actual": stored_id.to_string(),
            "base_cf_key_hex": hex(&base_key),
            "base_cf_value_blake3": hex(blake3::hash(&base_row).as_bytes()),
            "base_cf_decoded_modality": format!("{:?}", decoded.modality),
            "base_cf_input_hash": hex(&decoded.input_ref.hash),
            "metadata_len": decoded.metadata[STRUCTURED_METADATA_BYTES_LEN],
            "metadata_blake3": decoded.metadata[STRUCTURED_METADATA_BLAKE3],
            "ledger_rows": ledger_rows.len(),
            "deterministic_same_input_panel_salt": stored_id == record.cx_id(PANEL_VERSION, VAULT_SALT).unwrap(),
            "edge_empty_expected_hex": EXPECTED_EMPTY_HEX,
            "edge_empty_actual_hex": edge_empty_hex(),
            "edge_null_bytes_expected_hex": EXPECTED_NULL_BYTES_HEX,
            "edge_null_bytes_actual_hex": edge_null_bytes_hex(),
            "edge_negative_zero_expected_hex": EXPECTED_NEGATIVE_ZERO_HEX,
            "edge_negative_zero_actual_hex": edge_negative_zero_hex(),
            "edge_nan_error_actual": edge_nan_error(),
        })
    );
}

fn happy_record() -> StructuredRecord {
    let mut fields = BTreeMap::new();
    fields.insert("name".to_string(), StructuredValue::Text("SkySage".into()));
    fields.insert("speed".to_string(), StructuredValue::F64(1.5));
    fields.insert("can_fly".to_string(), StructuredValue::Bool(false));
    fields.insert("hits".to_string(), StructuredValue::U64(42));
    StructuredRecord::new("game_unit", fields).unwrap()
}

fn edge_empty_hex() -> String {
    let record = StructuredRecord::new("empty_row", BTreeMap::new()).unwrap();
    hex(&structured_input(&record).unwrap().bytes)
}

fn edge_null_bytes_hex() -> String {
    let fields = BTreeMap::from([
        ("optional".to_string(), StructuredValue::Null),
        ("blob".to_string(), StructuredValue::Bytes(vec![0, 1, 255])),
    ]);
    let record = StructuredRecord::new("artifact", fields).unwrap();
    hex(&structured_input(&record).unwrap().bytes)
}

fn edge_negative_zero_hex() -> String {
    let fields = BTreeMap::from([("zero".to_string(), StructuredValue::F64(-0.0))]);
    let record = StructuredRecord::new("math", fields).unwrap();
    hex(&structured_input(&record).unwrap().bytes)
}

fn edge_nan_error() -> &'static str {
    let fields = BTreeMap::from([("bad".to_string(), StructuredValue::F64(f64::NAN))]);
    StructuredRecord::new("math", fields).unwrap_err().code
}

fn unique_dir(name: &str) -> PathBuf {
    let mut dir = std::env::temp_dir();
    dir.push(format!(
        "calyx-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    dir
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
