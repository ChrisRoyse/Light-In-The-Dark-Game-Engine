use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::manifest::{ImmutableRef, ManifestStore};
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{CALYX_RECORD_SCHEMA_VIOLATION, Panel, VaultId, engine_structured_schema_catalog};
use calyx_registry::{
    Registry, StructuredFieldRoute, classify_structured_field_tag_name,
    construct_structured_catalog_panel, construct_structured_domain_panel, load_vault_panel_state,
    persist_vault_panel_state,
};
use serde_json::json;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

#[test]
fn issue1353_structured_panel_classifier_source_truth_fsv() {
    let root = fsv_root();
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create issue1353 fsv root");

    let happy = happy_path(&root.join("happy"));
    let unknown_tag = edge_unknown_tag(&root.join("edge-unknown-tag"));
    let missing_domain = edge_missing_domain(&root.join("edge-missing-domain"));
    let blank_domain = edge_blank_domain(&root.join("edge-blank-domain"));

    let readback = json!({
        "issue": 1353,
        "source_of_truth": "Aster vault CURRENT + manifest panel_ref + immutable panel JSON asset + load_vault_panel_state readback",
        "happy": happy,
        "edges": {
            "unknown_tag": unknown_tag,
            "missing_domain": missing_domain,
            "blank_domain": blank_domain,
        },
    });
    let readback_path = root.join("issue1353-structured-panel-classifier-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).expect("serialize readback"),
    )
    .expect("write issue1353 readback");

    println!("ISSUE1353_FSV_ROOT={}", root.display());
    println!("ISSUE1353_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());

    assert_eq!(readback["happy"]["before"]["slot_count"], 0);
    assert_eq!(readback["happy"]["after"]["loaded_slot_count"], 107);
    assert_eq!(readback["happy"]["after"]["decision_count"], 75);
    assert_eq!(readback["happy"]["after"]["missing_slots"], 0);
    assert_eq!(readback["happy"]["after"]["encode_fields"], 69);
    assert_eq!(readback["happy"]["after"]["dual_fields"], 6);
    assert_eq!(readback["happy"]["after"]["text_embedding_slots"], 6);
    assert_eq!(
        readback["edges"]["unknown_tag"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["missing_domain"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_eq!(
        readback["edges"]["blank_domain"]["error_code"],
        CALYX_RECORD_SCHEMA_VIOLATION
    );
    assert_edges_preserved_state(&readback["edges"]["unknown_tag"]);
    assert_edges_preserved_state(&readback["edges"]["missing_domain"]);
    assert_edges_preserved_state(&readback["edges"]["blank_domain"]);
}

fn happy_path(vault_dir: &Path) -> serde_json::Value {
    create_panel_vault(vault_dir);
    let before = panel_state(vault_dir);
    let catalog = engine_structured_schema_catalog();
    let plan = construct_structured_catalog_panel(&catalog, 1_353).expect("construct panel plan");
    let write = persist_vault_panel_state(vault_dir, &plan.panel, &Registry::new())
        .expect("persist structured panel");
    let manifest = ManifestStore::open(vault_dir)
        .load_current()
        .expect("load manifest after write");
    let panel_bytes = read_ref(vault_dir, &manifest.panel_ref);
    let loaded = load_vault_panel_state(vault_dir).expect("load persisted panel state");
    let slot_names = loaded
        .panel
        .slots
        .iter()
        .map(|slot| slot.slot_key.key().to_string())
        .collect::<BTreeSet<_>>();
    let expected_slots = plan
        .decisions
        .iter()
        .flat_map(|decision| decision.lenses.iter().map(|lens| lens.slot_name.clone()))
        .collect::<BTreeSet<_>>();
    let missing_slots = expected_slots
        .difference(&slot_names)
        .cloned()
        .collect::<Vec<_>>();
    let encode_fields = plan
        .decisions
        .iter()
        .filter(|decision| decision.route == StructuredFieldRoute::Encode)
        .count();
    let dual_fields = plan
        .decisions
        .iter()
        .filter(|decision| decision.route == StructuredFieldRoute::Dual)
        .count();
    let text_embedding_slots = loaded
        .panel
        .slots
        .iter()
        .filter(|slot| slot.slot_key.key().ends_with(".text_embedding"))
        .count();
    let first_slot = loaded
        .panel
        .slots
        .first()
        .expect("persisted panel has slots");
    json!({
        "vault_dir": vault_dir.display().to_string(),
        "before": before,
        "after": {
            "manifest_seq": manifest.manifest_seq,
            "panel_ref": manifest.panel_ref,
            "write_panel_ref": write.panel_ref,
            "panel_asset_blake3": blake3::hash(&panel_bytes).to_hex().to_string(),
            "panel_asset_bytes": panel_bytes.len(),
            "loaded_slot_count": loaded.panel.slots.len(),
            "decision_count": plan.decisions.len(),
            "expected_slot_count": expected_slots.len(),
            "missing_slots": missing_slots.len(),
            "catalog_field_count": catalog.total_field_count(),
            "catalog_domain_count": catalog.domain_count(),
            "encode_fields": encode_fields,
            "dual_fields": dual_fields,
            "text_embedding_slots": text_embedding_slots,
            "first_slot_key": first_slot.slot_key.key(),
            "first_slot_modality": format!("{:?}", first_slot.modality),
            "first_slot_shape": format!("{:?}", first_slot.shape),
        },
    })
}

fn edge_unknown_tag(vault_dir: &Path) -> serde_json::Value {
    create_panel_vault(vault_dir);
    let before = panel_state(vault_dir);
    let error = classify_structured_field_tag_name("latent-binary").unwrap_err();
    let after = panel_state(vault_dir);
    json!({
        "before": before,
        "error_code": error.code,
        "error_message": error.message,
        "after": after,
    })
}

fn edge_missing_domain(vault_dir: &Path) -> serde_json::Value {
    create_panel_vault(vault_dir);
    let before = panel_state(vault_dir);
    let catalog = engine_structured_schema_catalog();
    let error = construct_structured_domain_panel(&catalog, "missing", 1).unwrap_err();
    let after = panel_state(vault_dir);
    json!({
        "before": before,
        "error_code": error.code,
        "error_message": error.message,
        "after": after,
    })
}

fn edge_blank_domain(vault_dir: &Path) -> serde_json::Value {
    create_panel_vault(vault_dir);
    let before = panel_state(vault_dir);
    let catalog = engine_structured_schema_catalog();
    let error = construct_structured_domain_panel(&catalog, " ", 1).unwrap_err();
    let after = panel_state(vault_dir);
    json!({
        "before": before,
        "error_code": error.code,
        "error_message": error.message,
        "after": after,
    })
}

fn panel_state(vault_dir: &Path) -> serde_json::Value {
    let manifest = ManifestStore::open(vault_dir)
        .load_current()
        .expect("load current manifest");
    let loaded = load_vault_panel_state(vault_dir).expect("load panel state");
    json!({
        "manifest_seq": manifest.manifest_seq,
        "panel_ref": manifest.panel_ref,
        "slot_count": loaded.panel.slots.len(),
    })
}

fn assert_edges_preserved_state(edge: &serde_json::Value) {
    assert_eq!(
        edge["before"]["manifest_seq"],
        edge["after"]["manifest_seq"]
    );
    assert_eq!(edge["before"]["panel_ref"], edge["after"]["panel_ref"]);
    assert_eq!(edge["before"]["slot_count"], edge["after"]["slot_count"]);
}

fn read_ref(vault_dir: &Path, reference: &ImmutableRef) -> Vec<u8> {
    let path = vault_dir.join(&reference.logical_path);
    let bytes = fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "read immutable ref {} at {}: {error}",
            reference.logical_path,
            path.display()
        )
    });
    let actual = blake3::hash(&bytes).to_hex().to_string();
    assert_eq!(actual, reference.blake3_hex);
    bytes
}

fn create_panel_vault(vault_dir: &Path) {
    let _ = fs::remove_dir_all(vault_dir);
    let options = VaultOptions {
        panel: Some(empty_panel()),
        ..VaultOptions::default()
    };
    AsterVault::new_durable(
        vault_dir,
        vault_id(),
        b"issue1353-structured-panel-classifier".to_vec(),
        options,
    )
    .expect("create structured panel classifier vault");
}

fn empty_panel() -> Panel {
    Panel {
        version: 1,
        slots: Vec::new(),
        created_at: 1,
        kernel_ref: None,
        guard_ref: None,
    }
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV"
        .parse()
        .expect("issue1353 vault id")
}

fn fsv_root() -> PathBuf {
    if let Ok(root) = std::env::var("CALYX_FSV_ROOT") {
        return PathBuf::from(root).join("issue1353_structured_panel_classifier");
    }
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    PathBuf::from("target")
        .join("fsv")
        .join("issue1353_structured_panel_classifier")
        .join(format!("{}-{id}", process::id()))
}
