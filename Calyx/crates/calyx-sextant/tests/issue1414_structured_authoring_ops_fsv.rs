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
    StructuredAuthoringOperation, StructuredAuthoringRequest, StructuredAuthoringRun,
    StructuredAuthoringStatus, materialize_structured_authoring_op, read_structured_authoring_at,
    structured_authoring_key,
};
use serde_json::json;

mod sextant_support;

const ROLE_SLOT: SlotId = SlotId::new(31);
const ECON_SLOT: SlotId = SlotId::new(32);
const SOLO_SLOT: SlotId = SlotId::new(35);
const SPARSE_SLOT: SlotId = SlotId::new(36);

#[test]
fn issue1414_structured_authoring_ops_fsv_writes_aster_readback() {
    let root = fsv_root()
        .join("issue1414_structured_authoring_ops")
        .join(format!("{}-0", std::process::id()));
    fs::remove_dir_all(&root).ok();
    fs::create_dir_all(&root).unwrap();
    let vault = AsterVault::new_durable(
        root.join("vault"),
        vault_id(),
        b"issue1414-structured-authoring-salt".to_vec(),
        VaultOptions::default(),
    )
    .unwrap();

    let anchor = put_structured(
        &vault,
        b"issue1414/unit/anchor",
        1,
        "anchor",
        slots([
            (ROLE_SLOT, dense([1.0, 0.0])),
            (ECON_SLOT, dense([1.0, 0.0])),
        ]),
    );
    let agreeing = put_structured(
        &vault,
        b"issue1414/unit/agree",
        2,
        "agree",
        slots([
            (ROLE_SLOT, dense([0.99, 0.01])),
            (ECON_SLOT, dense([0.98, 0.02])),
        ]),
    );
    let contradictory = put_structured(
        &vault,
        b"issue1414/unit/contradictory",
        3,
        "contradictory",
        slots([
            (ROLE_SLOT, dense([1.0, 0.0])),
            (ECON_SLOT, dense([0.0, 1.0])),
        ]),
    );
    let unrelated = put_structured(
        &vault,
        b"issue1414/unit/unrelated",
        4,
        "unrelated",
        slots([
            (ROLE_SLOT, dense([0.0, 1.0])),
            (ECON_SLOT, dense([0.0, 1.0])),
        ]),
    );
    let solo = put_structured(
        &vault,
        b"issue1414/unit/solo",
        5,
        "solo",
        slots([(SOLO_SLOT, dense([1.0, 0.0]))]),
    );
    let sparse_subject = put_structured(
        &vault,
        b"issue1414/unit/sparse",
        6,
        "sparse",
        slots([(SPARSE_SLOT, sparse(4, [(0, 1.0), (2, 0.5)]))]),
    );
    vault.flush().unwrap();
    let source_snapshot = vault.latest_seq();
    let before = source_state(&vault);

    let neighbors = run(
        &vault,
        request(
            "issue1414-neighbors",
            StructuredAuthoringOperation::Neighbors,
            anchor,
            Some(ROLE_SLOT),
            Vec::new(),
            3,
            source_snapshot,
        ),
    );
    let define = run(
        &vault,
        request(
            "issue1414-define",
            StructuredAuthoringOperation::Define,
            anchor,
            Some(ROLE_SLOT),
            Vec::new(),
            4,
            source_snapshot,
        ),
    );
    let agree = run(
        &vault,
        request(
            "issue1414-agree",
            StructuredAuthoringOperation::Agree,
            anchor,
            None,
            Vec::new(),
            3,
            source_snapshot,
        ),
    );
    let disagree = run(
        &vault,
        request(
            "issue1414-disagree",
            StructuredAuthoringOperation::Disagree,
            anchor,
            None,
            Vec::new(),
            3,
            source_snapshot,
        ),
    );
    let no_neighbors = run(
        &vault,
        request(
            "issue1414-no-neighbors",
            StructuredAuthoringOperation::Neighbors,
            solo,
            Some(SOLO_SLOT),
            Vec::new(),
            3,
            source_snapshot,
        ),
    );
    let after_ops = source_state(&vault);

    assert_eq!(neighbors.row.hits[0].cx_id, contradictory);
    assert_eq!(define.row.definition.as_ref().unwrap().slots.len(), 2);
    assert_eq!(agree.row.hits[0].cx_id, agreeing);
    assert!(agree.row.hits[0].score > 0.97);
    assert_eq!(disagree.row.hits[0].cx_id, contradictory);
    assert!((disagree.row.hits[0].score - 1.0).abs() < 1e-6);
    assert_eq!(
        no_neighbors.row.status,
        StructuredAuthoringStatus::NoNeighbors
    );
    assert!(no_neighbors.row.hits.is_empty());
    assert_eq!(
        after_ops["graph_rows"].as_u64().unwrap(),
        before["graph_rows"].as_u64().unwrap() + 5
    );
    assert_eq!(
        after_ops["ledger_rows"].as_u64().unwrap(),
        before["ledger_rows"].as_u64().unwrap() + 5
    );

    let runs = [&neighbors, &define, &agree, &disagree, &no_neighbors];
    for run in runs {
        let loaded = read_structured_authoring_at(&vault, run.write_seq, &run.key)
            .unwrap()
            .unwrap();
        assert_eq!(loaded, run.row);
        let graph_bytes = vault
            .read_cf_at(run.write_seq, ColumnFamily::Graph, &run.key)
            .unwrap()
            .unwrap();
        assert_eq!(blake3_hex(&graph_bytes), run.graph_bytes_blake3);
    }

    let edges = json!({
        "no_neighbors_persisted": {
            "status": no_neighbors.row.status,
            "code": no_neighbors.row.code,
            "graph_row": graph_row(&vault, &no_neighbors),
        },
        "contradictory_request_preserves_state": failing_request(
            &vault,
            request(
                "issue1414-contradictory-request",
                StructuredAuthoringOperation::Agree,
                anchor,
                Some(ROLE_SLOT),
                Vec::new(),
                3,
                source_snapshot,
            ),
            CALYX_SEXTANT_QUERY_SHAPE,
        ),
        "missing_subject_preserves_state": failing_request(
            &vault,
            request(
                "issue1414-missing-subject",
                StructuredAuthoringOperation::Neighbors,
                CxId::from_bytes([0xee; 16]),
                Some(ROLE_SLOT),
                Vec::new(),
                3,
                source_snapshot,
            ),
            CALYX_SEXTANT_CX_MISSING,
        ),
        "sparse_subject_lens_preserves_state": failing_request(
            &vault,
            request(
                "issue1414-sparse-subject",
                StructuredAuthoringOperation::Neighbors,
                sparse_subject,
                Some(SPARSE_SLOT),
                Vec::new(),
                3,
                source_snapshot,
            ),
            CALYX_SEXTANT_VECTOR_SHAPE,
        ),
    });

    let readback = json!({
        "issue": 1414,
        "source_of_truth": "Aster durable Base, slot_31, slot_32, slot_35, Graph, and Ledger CF rows plus exact Graph-row byte readback",
        "synapse_manual_verification": "No Synapse/computer-control tools are exposed in this session; Calyx-only state was verified by direct durable Aster CF byte readback",
        "known_inputs": {
            "anchor": anchor.to_string(),
            "agree_expected_top": agreeing.to_string(),
            "disagree_expected_top": contradictory.to_string(),
            "neighbors_expected_top": contradictory.to_string(),
            "unrelated": unrelated.to_string(),
            "solo": solo.to_string(),
            "sparse_subject": sparse_subject.to_string(),
        },
        "before": before,
        "after_ops": after_ops,
        "runs": {
            "neighbors": neighbors,
            "define": define,
            "agree": agree,
            "disagree": disagree,
            "no_neighbors": no_neighbors,
        },
        "graph_rows": runs.iter().map(|run| graph_row(&vault, run)).collect::<Vec<_>>(),
        "source_cf_readback": {
            "base": cf_rows(&vault, ColumnFamily::Base),
            "slot_31": cf_rows(&vault, ColumnFamily::slot(ROLE_SLOT)),
            "slot_32": cf_rows(&vault, ColumnFamily::slot(ECON_SLOT)),
            "slot_35": cf_rows(&vault, ColumnFamily::slot(SOLO_SLOT)),
            "ledger": cf_rows(&vault, ColumnFamily::Ledger),
        },
        "decoded_slot_shapes": {
            "slot_31": decoded_slot_shapes(&vault, ROLE_SLOT),
            "slot_32": decoded_slot_shapes(&vault, ECON_SLOT),
            "slot_35": decoded_slot_shapes(&vault, SOLO_SLOT),
        },
        "edges": edges,
    });
    let readback_path = root.join("issue1414-structured-authoring-ops-readback.json");
    let readback_bytes = serde_json::to_vec_pretty(&readback).unwrap();
    fs::write(&readback_path, &readback_bytes).unwrap();
    let stored: serde_json::Value =
        serde_json::from_slice(&fs::read(&readback_path).unwrap()).unwrap();
    assert_eq!(stored["known_inputs"], readback["known_inputs"]);
    assert_eq!(
        stored["runs"]["neighbors"]["row"]["hits"][0]["cx_id"],
        contradictory.to_string()
    );
    assert_eq!(
        blake3_hex(&fs::read(&readback_path).unwrap()),
        blake3_hex(&readback_bytes)
    );
    sextant_support::write_root_file_blake3_sums(&root);
    println!("ISSUE1414_FSV_ROOT={}", root.display());
    println!("ISSUE1414_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());
}

fn run(vault: &AsterVault, request: StructuredAuthoringRequest) -> StructuredAuthoringRun {
    materialize_structured_authoring_op(vault, request).unwrap()
}

fn failing_request(
    vault: &AsterVault,
    request: StructuredAuthoringRequest,
    expected_code: &str,
) -> serde_json::Value {
    let before = source_state(vault);
    let error = materialize_structured_authoring_op(vault, request).unwrap_err();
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

fn request(
    action_id: &str,
    operation: StructuredAuthoringOperation,
    subject: CxId,
    lens: Option<SlotId>,
    slot_filter: Vec<SlotId>,
    k: usize,
    snapshot: u64,
) -> StructuredAuthoringRequest {
    let mut request = StructuredAuthoringRequest::new(action_id, operation, subject)
        .with_slot_filter(slot_filter)
        .with_k(k)
        .with_seed(1414)
        .with_explain(true)
        .at_snapshot(snapshot);
    if let Some(lens) = lens {
        request = request.with_lens(lens);
    }
    request
}

fn put_structured(
    vault: &AsterVault,
    input: &[u8],
    provenance_seq: u64,
    entity_kind: &str,
    slots: BTreeMap<SlotId, SlotVector>,
) -> CxId {
    let cx_id = vault.cx_id_for_input(input, 1414);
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
    metadata.insert("issue".to_string(), "1414".to_string());
    metadata.insert("entity_kind".to_string(), entity_kind.to_string());
    calyx_core::Constellation {
        cx_id,
        vault_id: vault_id(),
        panel_version: 1414,
        created_at: 1_783_200_000,
        input_ref: InputRef {
            hash: *blake3::hash(input).as_bytes(),
            pointer: Some(format!(
                "synthetic://issue1414/{}",
                String::from_utf8_lossy(input)
            )),
            redacted: false,
        },
        modality: Modality::Structured,
        slots,
        scalars: BTreeMap::new(),
        metadata,
        anchors: vec![Anchor {
            kind: AnchorKind::Label("issue1414_entity".to_string()),
            value: AnchorValue::Enum(entity_kind.to_string()),
            source: "issue1414-fsv".to_string(),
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
        "slot_35_rows": vault.scan_cf_at(vault.latest_seq(), ColumnFamily::slot(SOLO_SLOT)).unwrap().len(),
        "graph_keys_hex": raw_keys_hex(vault, ColumnFamily::Graph),
        "ledger_keys_hex": raw_keys_hex(vault, ColumnFamily::Ledger),
    })
}

fn graph_row(vault: &AsterVault, run: &StructuredAuthoringRun) -> serde_json::Value {
    let bytes = vault
        .read_cf_at(run.write_seq, ColumnFamily::Graph, &run.key)
        .unwrap()
        .unwrap();
    json!({
        "action_id": run.row.action_id,
        "key_hex": hex(&structured_authoring_key(&run.row.action_id)),
        "bytes_len": bytes.len(),
        "blake3": blake3_hex(&bytes),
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
