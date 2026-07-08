use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    Anchor, AnchorKind, AnchorValue, CxFlags, CxId, InputRef, LedgerRef, Modality, SlotId,
    SlotVector, SparseEntry, VaultId, VaultStore,
};
use calyx_sextant::{
    CALYX_SEXTANT_CX_MISSING, CALYX_SEXTANT_QUERY_SHAPE, CALYX_SEXTANT_VECTOR_SHAPE,
    StructuredSearchRequest, materialize_structured_search, read_structured_search_at,
};
use serde_json::json;

mod sextant_support;

const ROLE_SLOT: SlotId = SlotId::new(31);
const ECON_SLOT: SlotId = SlotId::new(32);
const TAG_SLOT: SlotId = SlotId::new(33);
const SPARSE_SLOT: SlotId = SlotId::new(34);

#[test]
fn issue1413_structured_multilens_search_fsv_writes_aster_readback() {
    let root = fsv_root()
        .join("issue1413_structured_multilens_search")
        .join(format!("{}-0", std::process::id()));
    fs::remove_dir_all(&root).ok();
    fs::create_dir_all(&root).unwrap();
    let vault_dir = root.join("vault");
    let vault = AsterVault::new_durable(
        &vault_dir,
        vault_id(),
        b"issue1413-structured-search-salt".to_vec(),
        VaultOptions::default(),
    )
    .unwrap();

    let footman = put_structured(
        &vault,
        b"issue1413/unit/footman",
        1,
        "unit",
        slots([
            (ROLE_SLOT, dense([1.0, 0.0])),
            (ECON_SLOT, dense([1.0, 0.0])),
            (TAG_SLOT, multi(2, vec![vec![1.0, 0.0], vec![0.85, 0.15]])),
        ]),
    );
    let knight = put_structured(
        &vault,
        b"issue1413/unit/knight",
        2,
        "unit",
        slots([
            (ROLE_SLOT, dense([0.99, 0.01])),
            (ECON_SLOT, dense([0.96, 0.04])),
            (TAG_SLOT, multi(2, vec![vec![0.98, 0.02], vec![0.84, 0.16]])),
        ]),
    );
    let sword = put_structured(
        &vault,
        b"issue1413/item/sword",
        3,
        "item",
        slots([
            (ROLE_SLOT, dense([0.92, 0.08])),
            (ECON_SLOT, dense([0.25, 0.75])),
            (TAG_SLOT, multi(2, vec![vec![0.90, 0.10], vec![0.45, 0.55]])),
        ]),
    );
    let fireball = put_structured(
        &vault,
        b"issue1413/ability/fireball",
        4,
        "ability",
        slots([
            (ROLE_SLOT, dense([0.05, 0.95])),
            (ECON_SLOT, dense([0.10, 0.90])),
            (TAG_SLOT, multi(2, vec![vec![0.05, 0.95], vec![0.20, 0.80]])),
        ]),
    );
    vault.flush().unwrap();
    let before = source_state(&vault);
    let source_snapshot = vault.latest_seq();

    let request = StructuredSearchRequest::new(
        "issue1413-known-unit-similarity",
        footman,
        vec![ROLE_SLOT, ECON_SLOT, TAG_SLOT],
    )
    .with_k(2)
    .with_ef(8)
    .with_explain(true)
    .with_seed(1413)
    .at_snapshot(source_snapshot);
    let run = materialize_structured_search(&vault, request).unwrap();
    let after = source_state(&vault);

    let loaded = read_structured_search_at(&vault, run.write_seq, &run.key)
        .unwrap()
        .unwrap();
    assert_eq!(loaded, run.row);
    let graph_bytes = vault
        .read_cf_at(run.write_seq, ColumnFamily::Graph, &run.key)
        .unwrap()
        .unwrap();
    assert_eq!(blake3_hex(&graph_bytes), run.graph_bytes_blake3);
    assert_eq!(run.row.hits.len(), 2);
    assert_eq!(run.row.hits[0].cx_id, knight);
    assert_eq!(run.row.hits[1].cx_id, sword);
    assert!(run.row.hits.iter().all(|hit| hit.cx_id != footman));
    assert!(run.row.hits.iter().all(|hit| hit.per_lens.len() >= 2));
    assert!(
        run.row
            .hits
            .iter()
            .all(|hit| hit.provenance_source == calyx_sextant::ProvenanceSource::Stored)
    );
    assert_eq!(before["graph_rows"], 0);
    assert_eq!(after["graph_rows"], 1);
    assert_eq!(
        after["ledger_rows"].as_u64().unwrap(),
        before["ledger_rows"].as_u64().unwrap() + 1
    );

    let sparse_query = put_structured(
        &vault,
        b"issue1413/edge/sparse-query",
        5,
        "unit",
        slots([(SPARSE_SLOT, sparse(4, [(0, 1.0), (2, 0.5)]))]),
    );
    vault.flush().unwrap();
    let edges = json!({
        "missing_query_preserves_state": failing_request(
            &vault,
            StructuredSearchRequest::new(
                "issue1413-missing-query",
                CxId::from_bytes([0xee; 16]),
                vec![ROLE_SLOT],
            ).with_k(1),
            CALYX_SEXTANT_CX_MISSING,
        ),
        "empty_slots_preserves_state": failing_request(
            &vault,
            StructuredSearchRequest::new("issue1413-empty-slots", footman, vec![]).with_k(1),
            CALYX_SEXTANT_QUERY_SHAPE,
        ),
        "duplicate_slots_preserves_state": failing_request(
            &vault,
            StructuredSearchRequest::new(
                "issue1413-duplicate-slots",
                footman,
                vec![ROLE_SLOT, ROLE_SLOT],
            ).with_k(1),
            CALYX_SEXTANT_QUERY_SHAPE,
        ),
        "sparse_query_preserves_state": failing_request(
            &vault,
            StructuredSearchRequest::new(
                "issue1413-sparse-query",
                sparse_query,
                vec![SPARSE_SLOT],
            ).with_k(1),
            CALYX_SEXTANT_VECTOR_SHAPE,
        ),
    });

    let readback = json!({
        "issue": 1413,
        "source_of_truth": "Aster durable Base, slot_31, slot_32, slot_33, Graph, and Ledger CF rows plus exact Graph-row byte readback",
        "synapse_manual_verification": "No Synapse/computer-control tools are exposed in this session; Calyx-only state was verified by direct durable Aster CF byte readback",
        "research_basis": [
            "https://cormack.uwaterloo.ca/cormacksigir09-rrf.pdf",
            "https://www.elastic.co/docs/reference/elasticsearch/rest-apis/reciprocal-rank-fusion",
            "https://learn.microsoft.com/en-us/azure/search/hybrid-search-ranking"
        ],
        "known_inputs": {
            "query": footman.to_string(),
            "expected_top": knight.to_string(),
            "expected_second": sword.to_string(),
            "distractor": fireball.to_string(),
            "slots": [ROLE_SLOT.get(), ECON_SLOT.get(), TAG_SLOT.get()],
        },
        "before": before,
        "after": after,
        "run": run,
        "loaded_row": loaded,
        "graph_row": {
            "key_hex": hex(&graph_bytes_key(&vault, &loaded.search_id)),
            "bytes_len": graph_bytes.len(),
            "blake3": blake3_hex(&graph_bytes),
        },
        "source_cf_readback": {
            "base": cf_rows(&vault, ColumnFamily::Base),
            "slot_31": cf_rows(&vault, ColumnFamily::slot(ROLE_SLOT)),
            "slot_32": cf_rows(&vault, ColumnFamily::slot(ECON_SLOT)),
            "slot_33": cf_rows(&vault, ColumnFamily::slot(TAG_SLOT)),
            "ledger": cf_rows(&vault, ColumnFamily::Ledger),
        },
        "decoded_slot_shapes": {
            "slot_31": decoded_slot_shapes(&vault, ROLE_SLOT),
            "slot_32": decoded_slot_shapes(&vault, ECON_SLOT),
            "slot_33": decoded_slot_shapes(&vault, TAG_SLOT),
        },
        "edges": edges,
    });
    let readback_path = root.join("issue1413-structured-multilens-search-readback.json");
    let readback_bytes = serde_json::to_vec_pretty(&readback).unwrap();
    fs::write(&readback_path, &readback_bytes).unwrap();
    let stored: serde_json::Value =
        serde_json::from_slice(&fs::read(&readback_path).unwrap()).unwrap();
    assert_eq!(stored["known_inputs"], readback["known_inputs"]);
    assert_eq!(stored["graph_row"]["blake3"], run.graph_bytes_blake3);
    assert_eq!(stored["loaded_row"]["hits"][0]["cx_id"], knight.to_string());
    assert_eq!(stored["loaded_row"]["hits"][1]["cx_id"], sword.to_string());
    assert_eq!(
        blake3_hex(&fs::read(&readback_path).unwrap()),
        blake3_hex(&readback_bytes)
    );
    sextant_support::write_root_file_blake3_sums(&root);
    println!("ISSUE1413_FSV_ROOT={}", root.display());
    println!("ISSUE1413_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());
}

fn failing_request(
    vault: &AsterVault,
    request: StructuredSearchRequest,
    expected_code: &str,
) -> serde_json::Value {
    let before = source_state(vault);
    let error = materialize_structured_search(vault, request).unwrap_err();
    let after = source_state(vault);
    assert_eq!(error.code, expected_code);
    assert_eq!(before, after);
    json!({
        "error_code": error.code,
        "error_message": error.message,
        "before": before,
        "after": after,
    })
}

fn put_structured(
    vault: &AsterVault,
    input: &[u8],
    provenance_seq: u64,
    entity_kind: &str,
    slots: BTreeMap<SlotId, SlotVector>,
) -> CxId {
    let cx_id = vault.cx_id_for_input(input, 1413);
    vault
        .put(constellation(
            cx_id,
            input,
            provenance_seq,
            entity_kind,
            slots,
        ))
        .unwrap();
    cx_id
}

fn constellation(
    cx_id: CxId,
    input: &[u8],
    provenance_seq: u64,
    entity_kind: &str,
    slots: BTreeMap<SlotId, SlotVector>,
) -> calyx_core::Constellation {
    let mut metadata = BTreeMap::new();
    metadata.insert("issue".to_string(), "1413".to_string());
    metadata.insert("entity_kind".to_string(), entity_kind.to_string());
    metadata.insert(
        "source_event_time_secs".to_string(),
        "1783200000".to_string(),
    );
    calyx_core::Constellation {
        cx_id,
        vault_id: vault_id(),
        panel_version: 1413,
        created_at: 1_783_200_000,
        input_ref: InputRef {
            hash: *blake3::hash(input).as_bytes(),
            pointer: Some(format!(
                "synthetic://issue1413/{}",
                String::from_utf8_lossy(input)
            )),
            redacted: false,
        },
        modality: Modality::Structured,
        slots,
        scalars: BTreeMap::new(),
        metadata,
        anchors: vec![Anchor {
            kind: AnchorKind::Label("issue1413_entity".to_string()),
            value: AnchorValue::Enum(entity_kind.to_string()),
            source: "issue1413-fsv".to_string(),
            observed_at: 1_783_200_000,
            confidence: 1.0,
        }],
        provenance: LedgerRef {
            seq: provenance_seq,
            hash: [provenance_seq as u8; 32],
        },
        flags: CxFlags::default(),
    }
}

fn source_state(vault: &AsterVault) -> serde_json::Value {
    json!({
        "latest_seq": vault.latest_seq(),
        "base_rows": vault.scan_cf_at(vault.latest_seq(), ColumnFamily::Base).unwrap().len(),
        "graph_rows": vault.scan_cf_at(vault.latest_seq(), ColumnFamily::Graph).unwrap().len(),
        "ledger_rows": vault.scan_cf_at(vault.latest_seq(), ColumnFamily::Ledger).unwrap().len(),
        "slot_31_rows": vault.scan_cf_at(vault.latest_seq(), ColumnFamily::slot(ROLE_SLOT)).unwrap().len(),
        "slot_32_rows": vault.scan_cf_at(vault.latest_seq(), ColumnFamily::slot(ECON_SLOT)).unwrap().len(),
        "slot_33_rows": vault.scan_cf_at(vault.latest_seq(), ColumnFamily::slot(TAG_SLOT)).unwrap().len(),
        "graph_keys_hex": raw_keys_hex(vault, ColumnFamily::Graph),
        "ledger_keys_hex": raw_keys_hex(vault, ColumnFamily::Ledger),
    })
}

fn cf_rows(vault: &AsterVault, cf: ColumnFamily) -> Vec<serde_json::Value> {
    vault
        .scan_cf_at(vault.latest_seq(), cf)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            json!({
                "key_hex": hex(&key),
                "value_len": value.len(),
                "value_blake3": blake3_hex(&value),
            })
        })
        .collect()
}

fn decoded_slot_shapes(vault: &AsterVault, slot: SlotId) -> Vec<serde_json::Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::slot(slot))
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            let vector = encode::decode_slot_vector(&value).unwrap();
            json!({
                "cx_hex": hex(&key),
                "shape": slot_shape(&vector),
                "blake3": blake3_hex(&value),
            })
        })
        .collect()
}

fn raw_keys_hex(vault: &AsterVault, cf: ColumnFamily) -> Vec<String> {
    vault
        .scan_cf_at(vault.latest_seq(), cf)
        .unwrap()
        .into_iter()
        .map(|(key, _)| hex(&key))
        .collect()
}

fn graph_bytes_key(_vault: &AsterVault, search_id: &str) -> Vec<u8> {
    calyx_sextant::structured_search_key(search_id)
}

fn dense<const N: usize>(data: [f32; N]) -> SlotVector {
    SlotVector::Dense {
        dim: N as u32,
        data: data.to_vec(),
    }
}

fn sparse<const N: usize>(dim: u32, entries: [(u32, f32); N]) -> SlotVector {
    SlotVector::Sparse {
        dim,
        entries: entries
            .into_iter()
            .map(|(idx, val)| SparseEntry { idx, val })
            .collect(),
    }
}

fn multi(token_dim: u32, tokens: Vec<Vec<f32>>) -> SlotVector {
    SlotVector::Multi { token_dim, tokens }
}

fn slots<const N: usize>(entries: [(SlotId, SlotVector); N]) -> BTreeMap<SlotId, SlotVector> {
    entries.into_iter().collect()
}

fn slot_shape(vector: &SlotVector) -> String {
    match vector {
        SlotVector::Dense { dim, .. } => format!("dense:{dim}"),
        SlotVector::Sparse { dim, .. } => format!("sparse:{dim}"),
        SlotVector::Multi { token_dim, .. } => format!("multi:{token_dim}"),
        SlotVector::Absent { .. } => "absent".to_string(),
    }
}

fn fsv_root() -> PathBuf {
    calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"))
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn blake3_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
