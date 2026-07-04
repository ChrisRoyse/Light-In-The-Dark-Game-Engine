use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::cf::{ColumnFamily, base_key, slot_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, FixedClock, Input, Modality, Panel, Slot, SlotId, SlotVector,
    StructuredRecord, StructuredValue, VaultId, VaultStore, engine_structured_schema_catalog,
};
use calyx_registry::{
    CALYX_PANEL_LENS_MISSING, IngestMicrobatchController, NormPolicy, OnnxFileSpec, OnnxLens,
    OnnxProviderPolicy, PoolingPolicy, Registry, STRUCTURED_TEXT_EMBEDDING_LENS,
    construct_structured_domain_panel, ingest_structured_records,
    materialize_panel_template_with_registry_lenses,
};
use serde_json::json;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

#[test]
#[ignore = "manual ONNX artifact FSV; requires local Xenova/bge-base-en-v1.5 ONNX cache and ORT runtime"]
fn issue1370_text_label_dual_encoding_persists_exact_and_text_slots_fsv() {
    let root = fsv_root();
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create issue1370 fsv root");

    let materialized = materialized_object_panel();
    let happy = happy_path(
        &root.join("happy"),
        &materialized.panel,
        &materialized.registry,
    );
    let missing = edge_missing_text_field(
        &root.join("edge-missing-text-field"),
        &materialized.panel,
        &materialized.registry,
    );
    let wrong_type = edge_wrong_text_type(
        &root.join("edge-wrong-text-type"),
        &materialized.panel,
        &materialized.registry,
    );
    let empty = edge_empty_text_field(
        &root.join("edge-empty-text-field"),
        &materialized.panel,
        &materialized.registry,
    );
    let missing_registry = edge_missing_registry_text_lens(&root.join("edge-missing-registry"));

    let readback = json!({
        "issue": 1370,
        "source_of_truth": "Aster durable vault Base CF rows, per-slot CF rows, Ledger CF rows, decoded constellation bytes, and loaded CxId readback",
        "materialized": {
            "template_name": materialized.template_name,
            "panel_version": materialized.panel.version,
            "registered_lenses": materialized.registry.lens_snapshots().len(),
            "inactive_unmaterialized_slots": materialized.inactive_unmaterialized_slots,
        },
        "happy": happy,
        "edges": {
            "missing_text_field": missing,
            "wrong_text_type": wrong_type,
            "empty_text_field": empty,
            "missing_registry_text_lens": missing_registry,
        },
    });
    let readback_path = root.join("issue1370-text-label-dual-encoding-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).expect("serialize readback"),
    )
    .expect("write issue1370 readback");
    println!("ISSUE1370_FSV_ROOT={}", root.display());
    println!("ISSUE1370_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());

    assert_eq!(readback["happy"]["before"]["base_rows"], 0);
    assert_eq!(readback["happy"]["after"]["base_rows"], 1);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 1);
    assert_eq!(readback["happy"]["text_embedding_slot_present"], true);
    assert_eq!(readback["happy"]["text_embedding_slot_correct"], true);
    assert_eq!(readback["happy"]["text_exact_slot_present"], true);
    assert_eq!(readback["happy"]["text_exact_slot_correct"], true);
    assert_eq!(
        readback["edges"]["missing_text_field"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["wrong_text_type"]["error_code"],
        "CALYX_LENS_UNREACHABLE"
    );
    assert_eq!(
        readback["edges"]["empty_text_field"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["missing_registry_text_lens"]["error_code"],
        CALYX_PANEL_LENS_MISSING
    );
    assert_edges_preserved_state(&readback["edges"]["missing_text_field"]);
    assert_edges_preserved_state(&readback["edges"]["wrong_text_type"]);
    assert_edges_preserved_state(&readback["edges"]["empty_text_field"]);
    assert_edges_preserved_state(&readback["edges"]["missing_registry_text_lens"]);
}

fn happy_path(vault_dir: &Path, panel: &Panel, registry: &Registry) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let record = object_record(StructuredValue::Text(
        "Crimson Medic restores allies over time".to_string(),
    ));
    let text = match record.fields.get("display_name").unwrap() {
        StructuredValue::Text(text) => text.clone(),
        _ => unreachable!("happy record uses text display_name"),
    };
    let text_slot = find_slot(panel, ".display_name.text_embedding");
    let exact_slot = find_slot(panel, ".display_name.text_exact");
    let active_slot_ids = active_slot_ids(panel);
    let before = aggregate_state(&vault, &active_slot_ids);
    let structured_input = record.to_input().expect("structured input");
    let text_input = text_input(&record, "display_name", &text);
    let expected_text = registry
        .measure(text_slot.lens_id, &text_input)
        .expect("direct text lens measure");
    let expected_exact = registry
        .measure(exact_slot.lens_id, &structured_input)
        .expect("direct exact lens measure");

    let commit = ingest_structured_records(
        &vault,
        panel,
        registry,
        std::slice::from_ref(&record),
        &IngestMicrobatchController::default(),
        13_700,
    )
    .expect("happy dual-encoding ingest");
    vault.flush().expect("flush issue1370 happy ingest");
    let after = aggregate_state(&vault, &active_slot_ids);
    assert_eq!(commit.measured_slot_count, active_slot_ids.len());
    assert_eq!(commit.ids.len(), 1);
    assert_eq!(commit.readout.acknowledged_inputs, 1);
    assert_eq!(commit.readout.outcomes.len(), active_slot_ids.len());

    let cx_id = commit.ids[0];
    let snapshot = vault.latest_seq();
    let base_cf_key = base_key(cx_id);
    let base_row = vault
        .read_cf_at(snapshot, ColumnFamily::Base, &base_cf_key)
        .unwrap()
        .expect("base row exists");
    let decoded = encode::decode_constellation_base(&base_row).unwrap();
    let loaded = vault.get(cx_id, snapshot).unwrap();
    assert_eq!(decoded.cx_id, cx_id);
    assert_eq!(loaded.cx_id, cx_id);
    assert_eq!(loaded.metadata, decoded.metadata);
    assert_eq!(loaded.scalars, decoded.scalars);
    assert_eq!(loaded.slots.len(), active_slot_ids.len());
    assert_eq!(decoded.slots.len(), active_slot_ids.len());

    let text_loaded = loaded
        .slots
        .get(&text_slot.slot_id)
        .expect("loaded text embedding slot");
    let exact_loaded = loaded
        .slots
        .get(&exact_slot.slot_id)
        .expect("loaded text exact slot");
    assert_eq!(text_loaded, &expected_text);
    assert_eq!(exact_loaded, &expected_exact);

    let text_cf = slot_cf_readback(&vault, snapshot, cx_id, text_slot, &expected_text);
    let exact_cf = slot_cf_readback(&vault, snapshot, cx_id, exact_slot, &expected_exact);
    let all_slot_cfs = panel
        .slots
        .iter()
        .filter(|slot| slot.state == calyx_core::SlotState::Active)
        .map(|slot| {
            let key = slot_key(cx_id);
            let bytes = vault
                .read_cf_at(snapshot, ColumnFamily::slot(slot.slot_id), &key)
                .unwrap()
                .unwrap_or_else(|| panic!("slot CF row missing for {}", slot.slot_key.key()));
            json!({
                "slot": slot.slot_key.key(),
                "slot_id": slot.slot_id.to_string(),
                "row_blake3": hex(blake3::hash(&bytes).as_bytes()),
            })
        })
        .collect::<Vec<_>>();

    json!({
        "vault_dir": vault_dir.display().to_string(),
        "before": before,
        "after": after,
        "cx_id": cx_id.to_string(),
        "panel_version": panel.version,
        "measured_slot_count": commit.measured_slot_count,
        "readout_outcomes": commit.readout.outcomes.len(),
        "ledger_payload_blake3": commit.ledger_payload_blake3,
        "base_cf_key_hex": hex(&base_cf_key),
        "base_cf_value_blake3": hex(blake3::hash(&base_row).as_bytes()),
        "decoded_slot_count": decoded.slots.len(),
        "loaded_slot_count": loaded.slots.len(),
        "loaded_metadata_matches_decoded": loaded.metadata == decoded.metadata,
        "loaded_scalars_matches_decoded": loaded.scalars == decoded.scalars,
        "text_embedding_slot": slot_summary(text_slot),
        "text_embedding_slot_present": loaded.slots.contains_key(&text_slot.slot_id),
        "text_embedding_slot_correct": text_loaded == &expected_text,
        "text_embedding_vector": slot_vector_summary(text_loaded),
        "text_embedding_expected": slot_vector_summary(&expected_text),
        "text_embedding_slot_cf": text_cf,
        "text_exact_slot": slot_summary(exact_slot),
        "text_exact_slot_present": loaded.slots.contains_key(&exact_slot.slot_id),
        "text_exact_slot_correct": exact_loaded == &expected_exact,
        "text_exact_vector": slot_vector_summary(exact_loaded),
        "text_exact_expected": slot_vector_summary(&expected_exact),
        "text_exact_slot_cf": exact_cf,
        "all_slot_cf_rows": all_slot_cfs,
    })
}

fn edge_missing_text_field(
    vault_dir: &Path,
    panel: &Panel,
    registry: &Registry,
) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let active_slot_ids = active_slot_ids(panel);
    let mut record = object_record(StructuredValue::Text("will be removed".to_string()));
    record.fields.remove("display_name");
    ingest_edge(vault_dir, &vault, panel, registry, record, &active_slot_ids)
}

fn edge_wrong_text_type(vault_dir: &Path, panel: &Panel, registry: &Registry) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let active_slot_ids = active_slot_ids(panel);
    let record = object_record(StructuredValue::U64(42));
    ingest_edge(vault_dir, &vault, panel, registry, record, &active_slot_ids)
}

fn edge_empty_text_field(
    vault_dir: &Path,
    panel: &Panel,
    registry: &Registry,
) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let active_slot_ids = active_slot_ids(panel);
    let record = object_record(StructuredValue::Text("   ".to_string()));
    ingest_edge(vault_dir, &vault, panel, registry, record, &active_slot_ids)
}

fn ingest_edge(
    vault_dir: &Path,
    vault: &AsterVault<FixedClock>,
    panel: &Panel,
    registry: &Registry,
    record: StructuredRecord,
    active_slot_ids: &[SlotId],
) -> serde_json::Value {
    let before = aggregate_state(vault, active_slot_ids);
    let error = ingest_structured_records(
        vault,
        panel,
        registry,
        &[record],
        &IngestMicrobatchController::default(),
        13_701,
    )
    .unwrap_err();
    vault.flush().expect("flush edge vault");
    let after = aggregate_state(vault, active_slot_ids);
    json!({
        "vault_dir": vault_dir.display().to_string(),
        "before": before,
        "error_code": error.code,
        "error_message": error.message,
        "after": after,
    })
}

fn edge_missing_registry_text_lens(vault_dir: &Path) -> serde_json::Value {
    let vault = create_vault(vault_dir);
    let before = aggregate_state(&vault, &[]);
    let catalog = engine_structured_schema_catalog();
    let plan = construct_structured_domain_panel(&catalog, "object", 13_700)
        .expect("construct object panel");
    let error = match materialize_panel_template_with_registry_lenses(
        &plan.template,
        13_700,
        Registry::new(),
    ) {
        Ok(_) => panic!("strict materialization without registry text lens must fail"),
        Err(error) => error,
    };
    vault.flush().expect("flush missing registry vault");
    let after = aggregate_state(&vault, &[]);
    json!({
        "vault_dir": vault_dir.display().to_string(),
        "before": before,
        "error_code": error.code,
        "error_message": error.message,
        "after": after,
    })
}

fn materialized_object_panel() -> calyx_registry::MaterializedPanelTemplate {
    let catalog = engine_structured_schema_catalog();
    let plan =
        construct_structured_domain_panel(&catalog, "object", 13_700).expect("object panel plan");
    let mut registry = Registry::new();
    let text = real_onnx_text_lens();
    let text_spec = text.lens_spec();
    let text_contract = text.contract().clone();
    registry
        .register_frozen_with_spec(text, text_contract, text_spec)
        .expect("register structured text ONNX lens");
    let materialized =
        materialize_panel_template_with_registry_lenses(&plan.template, 13_700, registry)
            .expect("strict materialize object panel");
    assert!(materialized.inactive_unmaterialized_slots.is_empty());
    assert!(materialized.panel.slots.iter().any(|slot| {
        slot.slot_key
            .key()
            .ends_with(".display_name.text_embedding")
    }));
    materialized
}

fn real_onnx_text_lens() -> OnnxLens {
    let snapshot = repo_root()
        .join(".hf-cache")
        .join("models--Xenova--bge-base-en-v1.5")
        .join("snapshots")
        .join("4d6cd88e18e51a5e020c2c305726d76ada9c03cf");
    let model = snapshot.join("onnx").join("model.onnx");
    let tokenizer = snapshot.join("tokenizer.json");
    let config = snapshot.join("config.json");
    let special_tokens = snapshot.join("special_tokens_map.json");
    let tokenizer_config = snapshot.join("tokenizer_config.json");
    for path in [
        &model,
        &tokenizer,
        &config,
        &special_tokens,
        &tokenizer_config,
    ] {
        assert!(
            path.is_file(),
            "required local ONNX artifact is missing: {}",
            path.display()
        );
    }
    let mut spec = OnnxFileSpec::text(
        STRUCTURED_TEXT_EMBEDDING_LENS,
        "Xenova/bge-base-en-v1.5",
        model.clone(),
        tokenizer.clone(),
        config.clone(),
        PoolingPolicy::Mean,
        NormPolicy::unit(),
    )
    .with_provider_policy(OnnxProviderPolicy::CpuExplicit)
    .with_expected_shape(calyx_core::SlotShape::Dense(768))
    .with_max_batch(4);
    spec.contract_paths = vec![model, tokenizer, config, special_tokens, tokenizer_config];
    OnnxLens::from_files(spec).expect("load local Xenova BGE ONNX text lens")
}

fn object_record(display_name: StructuredValue) -> StructuredRecord {
    StructuredRecord::new(
        "game_object",
        BTreeMap::from([
            (
                "object_id".to_string(),
                StructuredValue::Text("obj-crimson-medic".to_string()),
            ),
            (
                "kind".to_string(),
                StructuredValue::Text("unit".to_string()),
            ),
            ("display_name".to_string(), display_name),
            (
                "stats".to_string(),
                StructuredValue::Text("hp=64|heal=12|cooldown=4".to_string()),
            ),
            ("cost".to_string(), StructuredValue::U64(175)),
            (
                "tech_tree_refs".to_string(),
                StructuredValue::Text("alchemy_lab|field_medicine".to_string()),
            ),
        ]),
    )
    .expect("build game object record")
}

fn slot_cf_readback(
    vault: &AsterVault<FixedClock>,
    snapshot: u64,
    cx_id: calyx_core::CxId,
    slot: &Slot,
    expected: &SlotVector,
) -> serde_json::Value {
    let key = slot_key(cx_id);
    let row = vault
        .read_cf_at(snapshot, ColumnFamily::slot(slot.slot_id), &key)
        .unwrap()
        .unwrap_or_else(|| panic!("slot CF row missing for {}", slot.slot_key.key()));
    let decoded = encode::decode_slot_vector(&row).expect("decode slot CF vector");
    assert_eq!(&decoded, expected);
    json!({
        "slot": slot.slot_key.key(),
        "slot_id": slot.slot_id.to_string(),
        "cf": ColumnFamily::slot(slot.slot_id).name(),
        "key_hex": hex(&key),
        "row_blake3": hex(blake3::hash(&row).as_bytes()),
        "decoded": slot_vector_summary(&decoded),
    })
}

fn find_slot<'a>(panel: &'a Panel, suffix: &str) -> &'a Slot {
    panel
        .slots
        .iter()
        .find(|slot| {
            slot.state == calyx_core::SlotState::Active && slot.slot_key.key().ends_with(suffix)
        })
        .unwrap_or_else(|| panic!("slot ending {suffix} missing"))
}

fn active_slot_ids(panel: &Panel) -> Vec<SlotId> {
    panel
        .slots
        .iter()
        .filter(|slot| slot.state == calyx_core::SlotState::Active)
        .map(|slot| slot.slot_id)
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
struct AggregateState {
    latest_seq: u64,
    base_rows: usize,
    ledger_rows: usize,
    slot_rows: usize,
}

fn aggregate_state(vault: &AsterVault<FixedClock>, slots: &[SlotId]) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        latest_seq: snapshot,
        base_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Base)
            .unwrap()
            .len(),
        ledger_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Ledger)
            .unwrap()
            .len(),
        slot_rows: slots
            .iter()
            .map(|slot| {
                vault
                    .scan_cf_at(snapshot, ColumnFamily::slot(*slot))
                    .unwrap()
                    .len()
            })
            .sum(),
    }
}

fn assert_edges_preserved_state(edge: &serde_json::Value) {
    assert_eq!(edge["before"]["base_rows"], edge["after"]["base_rows"]);
    assert_eq!(edge["before"]["ledger_rows"], edge["after"]["ledger_rows"]);
    assert_eq!(edge["before"]["slot_rows"], edge["after"]["slot_rows"]);
}

fn text_input(record: &StructuredRecord, field: &str, text: &str) -> Input {
    Input::new(Modality::Text, text.as_bytes().to_vec())
        .with_pointer(format!("structured://{}/{field}", record.entity_type))
}

fn create_vault(vault_dir: &Path) -> AsterVault<FixedClock> {
    let _ = fs::remove_dir_all(vault_dir);
    AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue1370-text-label-dual-encoding".to_vec(),
        VaultOptions::default(),
        FixedClock::new(13_700),
    )
    .expect("create issue1370 vault")
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV"
        .parse()
        .expect("issue1370 vault id")
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("calyx-registry manifest is three levels below repo root")
        .to_path_buf()
}

fn fsv_root() -> PathBuf {
    if let Some(root) = std::env::var_os("CALYX_FSV_ROOT") {
        return PathBuf::from(root).join("issue1370_text_label_dual_encoding");
    }
    PathBuf::from("target")
        .join("fsv")
        .join("issue1370_text_label_dual_encoding")
        .join(format!(
            "{}-{}",
            process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ))
}

fn slot_summary(slot: &Slot) -> serde_json::Value {
    json!({
        "slot": slot.slot_key.key(),
        "slot_id": slot.slot_id.to_string(),
        "lens_id": slot.lens_id.to_string(),
        "shape": format!("{:?}", slot.shape),
        "modality": format!("{:?}", slot.modality),
    })
}

fn slot_vector_summary(vector: &SlotVector) -> serde_json::Value {
    match vector {
        SlotVector::Dense { dim, data } => json!({
            "kind": "dense",
            "dim": dim,
            "len": data.len(),
            "blake3": dense_blake3(data),
            "l2_norm": l2_norm(data),
        }),
        SlotVector::Sparse { dim, entries } => json!({
            "kind": "sparse",
            "dim": dim,
            "entries": entries.len(),
        }),
        SlotVector::Multi { token_dim, tokens } => json!({
            "kind": "multi",
            "token_dim": token_dim,
            "tokens": tokens.len(),
        }),
        SlotVector::Absent { reason } => json!({
            "kind": "absent",
            "reason": format!("{reason:?}"),
        }),
    }
}

fn dense_blake3(data: &[f32]) -> String {
    let mut bytes = Vec::with_capacity(std::mem::size_of_val(data));
    for value in data {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    hex(blake3::hash(&bytes).as_bytes())
}

fn l2_norm(data: &[f32]) -> f32 {
    data.iter().map(|value| value * value).sum::<f32>().sqrt()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
