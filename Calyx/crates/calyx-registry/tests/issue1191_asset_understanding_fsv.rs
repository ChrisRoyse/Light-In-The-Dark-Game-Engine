use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::cf::{ColumnFamily, base_key, slot_key};
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{
    Asymmetry, CxId, Lens, Modality, Panel, QuantPolicy, Slot, SlotId, SlotKey, SlotState, VaultId,
    VaultStore,
};
use calyx_registry::{
    AlgorithmicEncoder, AlgorithmicLens, CALYX_ASSET_BYTES_INVALID,
    CALYX_ASSET_MODALITY_UNSUPPORTED, CALYX_PANEL_LENS_MISSING, ImportedAsset, Registry,
    VaultPanelState, understand_imported_asset,
};
use serde::Serialize;
use serde_json::json;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

#[test]
fn issue1191_asset_understanding_persists_tags_and_edges_fail_closed() {
    let (root, keep_root) = fsv_root();
    reset_dir(&root);
    let vault_dir = root.join("vault");
    let vault = AsterVault::new_durable(
        &vault_dir,
        vault_id(),
        b"issue1191-asset-understanding",
        VaultOptions::default(),
    )
    .unwrap();

    let before = aggregate_state(&vault);
    let happy = happy_assets(&vault);
    let after_happy = aggregate_state(&vault);
    assert_eq!(after_happy.base_rows, before.base_rows + happy.len());

    let edges = edge_cases(&vault);
    let after_edges = aggregate_state(&vault);
    assert_eq!(after_edges, after_happy);

    let readback = json!({
        "issue": 1191,
        "source_of_truth": "Aster durable vault Base CF, per-slot CF rows, and VaultStore::get readbacks",
        "vault_dir": vault_dir,
        "before": before,
        "happy": happy,
        "after_happy": after_happy,
        "edges": edges,
        "after_edges": after_edges,
    });
    let path = root.join("issue1191-asset-understanding-readback.json");
    fs::write(&path, serde_json::to_vec_pretty(&readback).unwrap()).unwrap();
    println!("ISSUE1191_FSV_ROOT={}", root.display());
    println!("ISSUE1191_READBACK={}", path.display());

    if !keep_root {
        fs::remove_dir_all(root).unwrap();
    }
}

fn happy_assets(vault: &AsterVault) -> Vec<serde_json::Value> {
    let cases = vec![
        (
            "text",
            Modality::Text,
            b"crystal dialogue quest lantern village".to_vec(),
            "Crystal Dialogue",
            "text:crystal",
        ),
        (
            "image",
            Modality::Image,
            png_1x1(),
            "Crystal Icon",
            "image:png",
        ),
        (
            "audio",
            Modality::Audio,
            wav_header(),
            "Crystal Chime",
            "audio:wav",
        ),
        (
            "mesh",
            Modality::Structured,
            gltf_mesh(),
            "Crystal Mesh",
            "mesh:gltf",
        ),
    ];
    cases
        .into_iter()
        .map(|(name, modality, bytes, title, expected_tag)| {
            let state = state_for(modality, 10);
            let asset = asset(name, title, modality, bytes);
            let before = aggregate_state(vault);
            let report = understand_imported_asset(vault, &state, asset.clone(), 1191).unwrap();
            let stored = vault.get(report.cx_id, vault.snapshot()).unwrap();
            let after = storage_state(vault, report.cx_id, &stored);
            assert_eq!(
                stored.metadata_value("asset.id"),
                Some(asset.asset_id.as_str())
            );
            assert!(
                stored
                    .metadata_value("asset.auto_tags")
                    .unwrap()
                    .split(',')
                    .any(|tag| tag == expected_tag)
            );
            assert_eq!(after.slot_rows, 10);
            json!({
                "name": name,
                "expected_tag": expected_tag,
                "before": before,
                "report": report,
                "stored_metadata": stored.metadata,
                "stored_slots": stored.slots.len(),
                "after": after,
            })
        })
        .collect()
}

fn edge_cases(vault: &AsterVault) -> Vec<serde_json::Value> {
    vec![
        edge(
            vault,
            "empty_text",
            state_for(Modality::Text, 10),
            asset("empty", "Empty Text", Modality::Text, Vec::new()),
            CALYX_ASSET_BYTES_INVALID,
        ),
        edge(
            vault,
            "unsupported_video",
            state_for(Modality::Text, 10),
            asset(
                "video",
                "Video Clip",
                Modality::Video,
                b"not-video".to_vec(),
            ),
            CALYX_ASSET_MODALITY_UNSUPPORTED,
        ),
        edge(
            vault,
            "corrupt_image",
            state_for(Modality::Image, 10),
            asset(
                "bad-image",
                "Broken Image",
                Modality::Image,
                b"not-a-png-or-jpeg".to_vec(),
            ),
            CALYX_ASSET_BYTES_INVALID,
        ),
        edge(
            vault,
            "panel_under_minimum",
            state_for(Modality::Text, 9),
            asset(
                "under-panel",
                "Under Panel",
                Modality::Text,
                b"valid text but too few lenses".to_vec(),
            ),
            CALYX_PANEL_LENS_MISSING,
        ),
    ]
}

fn edge(
    vault: &AsterVault,
    name: &str,
    state: VaultPanelState,
    asset: ImportedAsset,
    expected_code: &'static str,
) -> serde_json::Value {
    let before = aggregate_state(vault);
    let error = understand_imported_asset(vault, &state, asset, 1191).unwrap_err();
    let after = aggregate_state(vault);
    assert_eq!(error.code, expected_code);
    assert_eq!(after, before);
    json!({
        "name": name,
        "expected_code": expected_code,
        "actual_code": error.code,
        "message": error.message,
        "before": before,
        "after": after,
        "state_unchanged": before == after,
    })
}

fn state_for(modality: Modality, slots: usize) -> VaultPanelState {
    let mut registry = Registry::new();
    let mut panel_slots = Vec::new();
    for index in 0..slots {
        let encoder = encoders()[index % encoders().len()];
        let lens =
            AlgorithmicLens::new(format!("issue1191-{modality:?}-{index}"), modality, encoder);
        let lens_id = registry
            .register_frozen(lens.clone(), lens.contract().clone())
            .unwrap();
        let slot_id = SlotId::new(index as u16);
        panel_slots.push(Slot {
            slot_id,
            slot_key: SlotKey::new(slot_id, format!("issue1191-slot-{index}")),
            lens_id,
            shape: lens.shape(),
            modality,
            asymmetry: Asymmetry::None,
            quant: QuantPolicy::None,
            resource: Default::default(),
            axis: Some(format!("issue1191-axis-{index}")),
            retrieval_only: false,
            excluded_from_dedup: false,
            bits_about: BTreeMap::new(),
            state: SlotState::Active,
            added_at_panel_version: 1,
        });
    }
    VaultPanelState {
        panel: Panel {
            version: slots as u32,
            slots: panel_slots,
            created_at: 1191,
            kernel_ref: None,
            guard_ref: None,
        },
        registry,
        registry_snapshot: None,
    }
}

fn encoders() -> [AlgorithmicEncoder; 10] {
    [
        AlgorithmicEncoder::ByteFeatures,
        AlgorithmicEncoder::Scalar,
        AlgorithmicEncoder::OneHot { buckets: 8 },
        AlgorithmicEncoder::OneHot { buckets: 16 },
        AlgorithmicEncoder::OneHot { buckets: 32 },
        AlgorithmicEncoder::SparseKeywords { dim: 64 },
        AlgorithmicEncoder::SparseKeywords { dim: 128 },
        AlgorithmicEncoder::TokenHash { token_dim: 4 },
        AlgorithmicEncoder::TokenHash { token_dim: 8 },
        AlgorithmicEncoder::AstStyle,
    ]
}

fn asset(name: &str, title: &str, modality: Modality, bytes: Vec<u8>) -> ImportedAsset {
    ImportedAsset {
        asset_id: format!("issue1191-{name}"),
        title: title.to_string(),
        source_uri: format!("fixture://issue1191/{name}"),
        modality,
        bytes,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct AggregateState {
    snapshot: u64,
    base_rows: usize,
    ledger_rows: usize,
}

fn aggregate_state(vault: &AsterVault) -> AggregateState {
    let snapshot = vault.snapshot();
    AggregateState {
        snapshot,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct StoredState {
    snapshot: u64,
    base_present: bool,
    slot_rows: usize,
    ledger_rows: usize,
}

fn storage_state(
    vault: &AsterVault,
    cx_id: CxId,
    stored: &calyx_core::Constellation,
) -> StoredState {
    let snapshot = vault.snapshot();
    let slot_rows = stored
        .slots
        .keys()
        .filter(|slot| {
            vault
                .read_cf_at(snapshot, ColumnFamily::slot(**slot), &slot_key(cx_id))
                .unwrap()
                .is_some()
        })
        .count();
    StoredState {
        snapshot,
        base_present: vault
            .read_cf_at(snapshot, ColumnFamily::Base, &base_key(cx_id))
            .unwrap()
            .is_some(),
        slot_rows,
        ledger_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Ledger)
            .unwrap()
            .len(),
    }
}

fn png_1x1() -> Vec<u8> {
    vec![
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, b'I', b'H', b'D', b'R', 0,
        0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0x0a, b'I', b'D',
        b'A', b'T', 0x78, 0x9c, 0x63, 0, 0x01, 0, 0, 0x05, 0, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0, 0,
        0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82,
    ]
}

fn wav_header() -> Vec<u8> {
    vec![
        b'R', b'I', b'F', b'F', 36, 0, 0, 0, b'W', b'A', b'V', b'E', b'f', b'm', b't', b' ', 16, 0,
        0, 0, 1, 0, 1, 0, 0x40, 0x1f, 0, 0, 0x40, 0x1f, 0, 0, 1, 0, 8, 0, b'd', b'a', b't', b'a',
        0, 0, 0, 0,
    ]
}

fn gltf_mesh() -> Vec<u8> {
    br#"{"asset":{"version":"2.0"},"meshes":[{"primitives":[]}]}"#.to_vec()
}

fn reset_dir(path: &Path) {
    let _ = fs::remove_dir_all(path);
    fs::create_dir_all(path).unwrap();
}

fn fsv_root() -> (PathBuf, bool) {
    if let Some(root) = std::env::var_os("CALYX_FSV_ROOT") {
        return (PathBuf::from(root), true);
    }
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    (
        std::env::temp_dir().join(format!("calyx-registry-issue1191-{id}")),
        false,
    )
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}
