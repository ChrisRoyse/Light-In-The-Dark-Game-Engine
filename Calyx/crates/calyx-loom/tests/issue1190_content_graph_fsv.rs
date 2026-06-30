use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{
    Constellation, CxFlags, CxId, InputRef, LedgerRef, Modality, SlotId, SlotVector, VaultId,
    VaultStore,
};
use calyx_loom::{
    CALYX_LOOM_CONTENT_GRAPH_ITEM_MISSING, ContentGraphConfig, ContentRelationshipKind,
    content_item_from_constellation, import_content_graph_item, more_like_this,
};
use serde_json::{Value, json};

#[test]
fn issue1190_content_graph_dedup_more_like_this_fsv() {
    let (root, keep) = fsv_root();
    reset_dir(&root);
    let vault_dir = root.join("vault");
    let vault = AsterVault::new_durable(
        &vault_dir,
        vault_id(),
        b"issue1190-content-graph",
        VaultOptions::default(),
    )
    .expect("open durable vault");
    let config = ContentGraphConfig {
        duplicate_threshold: 0.95,
        similar_threshold: 0.80,
        max_neighbors: 8,
    };
    let before = raw_state(&vault);

    let base = put_and_item(
        &vault,
        1,
        "asset:crystal-core",
        "Crystal Core",
        base_slots(),
    );
    let base_report = import_content_graph_item(&vault, base.clone(), &config).unwrap();

    let threshold_before = raw_state(&vault);
    let related = put_and_item(
        &vault,
        2,
        "asset:crystal-lit",
        "Crystal Lit",
        boundary_slots(),
    );
    let related_report = import_content_graph_item(&vault, related.clone(), &config).unwrap();
    let threshold_after = raw_state(&vault);
    assert_eq!(related_report.written_edges, 1);
    assert_eq!(
        related_report.neighbors[0].relation,
        ContentRelationshipKind::Similar
    );
    assert!((related_report.neighbors[0].score - 0.8).abs() < 1.0e-6);

    let happy_before = raw_state(&vault);
    let dupe = put_and_item(
        &vault,
        3,
        "asset:crystal-copy",
        "Crystal Copy",
        base_slots(),
    );
    let dupe_report = import_content_graph_item(&vault, dupe.clone(), &config).unwrap();
    let happy_after = raw_state(&vault);
    assert_eq!(dupe_report.written_edges, 2);
    assert_eq!(
        dupe_report.duplicate.as_ref().unwrap().relation,
        ContentRelationshipKind::Duplicate
    );
    let base_neighbors = more_like_this(&vault, base.cx_id, 8).unwrap();
    assert_eq!(base_neighbors.len(), 2);
    assert_eq!(
        base_neighbors[0].relation,
        ContentRelationshipKind::Duplicate
    );
    assert_eq!(base_neighbors[1].relation, ContentRelationshipKind::Similar);

    let unique_before = raw_state(&vault);
    let unique = put_and_item(&vault, 4, "asset:obsidian", "Obsidian", unique_slots());
    let unique_report = import_content_graph_item(&vault, unique.clone(), &config).unwrap();
    let unique_after = raw_state(&vault);
    assert_eq!(unique_report.written_edges, 0);
    assert!(more_like_this(&vault, unique.cx_id, 8).unwrap().is_empty());

    let disconnected_before = raw_state(&vault);
    let disconnected_neighbors = more_like_this(&vault, unique.cx_id, 8).unwrap();
    let missing_error = more_like_this(&vault, cx(99), 8).unwrap_err();
    let disconnected_after = raw_state(&vault);
    assert!(disconnected_neighbors.is_empty());
    assert_eq!(missing_error.code, CALYX_LOOM_CONTENT_GRAPH_ITEM_MISSING);

    vault.flush().unwrap();
    let reopened = AsterVault::new_durable(
        &vault_dir,
        vault_id(),
        b"issue1190-content-graph",
        VaultOptions::default(),
    )
    .expect("reopen durable vault");
    let reopened_neighbors = more_like_this(&reopened, base.cx_id, 8).unwrap();
    assert_eq!(reopened_neighbors, base_neighbors);

    let report = json!({
        "issue": 1190,
        "source_of_truth": {
            "vault_dir": vault_dir.display().to_string(),
            "base_cf": "constellation Base rows and slot CF rows",
            "graph_cf": "PlainGraph rows in ColumnFamily::Graph",
        },
        "before": before,
        "happy_path": {
            "before": happy_before,
            "after": happy_after,
            "duplicate_report": dupe_report,
            "base_neighbors": base_neighbors,
        },
        "edge_cases": {
            "threshold_boundary": {
                "expected": "score 0.80 is included as similar because threshold is inclusive",
                "before": threshold_before,
                "after": threshold_after,
                "report": related_report,
            },
            "unique_no_false_dupes": {
                "expected": "unique item writes a node but no relationship edges",
                "before": unique_before,
                "after": unique_after,
                "report": unique_report,
            },
            "disconnected_and_missing": {
                "expected": "disconnected node has no neighbors; missing source fails closed",
                "before": disconnected_before,
                "after": disconnected_after,
                "neighbors": disconnected_neighbors,
                "missing_error": missing_error.code,
            }
        },
        "initial_import": base_report,
        "after_reopen": {
            "state": raw_state(&reopened),
            "base_neighbors": reopened_neighbors,
        },
        "physical_files": physical_files(&vault_dir),
    });
    let report_path = root.join("issue1190-content-graph-readback.json");
    write_json(&report_path, &report);
    write_blake3_manifest(&root, std::slice::from_ref(&report_path));
    println!("issue1190_fsv_root={}", root.display());
    println!("issue1190_fsv_report={}", report_path.display());
    println!("{}", serde_json::to_string_pretty(&report).unwrap());

    if !keep {
        fs::remove_dir_all(root).unwrap();
    }
}

fn put_and_item(
    vault: &AsterVault,
    seed: u8,
    asset_id: &str,
    title: &str,
    slots: BTreeMap<SlotId, Vec<f32>>,
) -> calyx_loom::ContentGraphItem {
    let cx = constellation(vault, seed, asset_id, title, slots);
    vault.put(cx.clone()).expect("put real constellation");
    let stored = vault
        .get(cx.cx_id, vault.latest_seq())
        .expect("read base row");
    assert_eq!(stored.metadata_value("asset_id"), Some(asset_id));
    content_item_from_constellation(&stored, asset_id, title).expect("content graph item")
}

fn constellation(
    vault: &AsterVault,
    seed: u8,
    asset_id: &str,
    title: &str,
    slots: BTreeMap<SlotId, Vec<f32>>,
) -> Constellation {
    let cx_id = cx(seed);
    let slots = slots
        .into_iter()
        .map(|(slot, data)| {
            let dim = data.len() as u32;
            (slot, SlotVector::Dense { dim, data })
        })
        .collect();
    Constellation {
        cx_id,
        vault_id: vault.vault_id(),
        panel_version: 1190,
        created_at: 1_786_512_000 + u64::from(seed),
        input_ref: InputRef {
            hash: [seed; 32],
            pointer: Some(format!("synthetic://issue1190/{asset_id}")),
            redacted: false,
        },
        modality: Modality::Text,
        slots,
        scalars: BTreeMap::new(),
        metadata: BTreeMap::from([
            ("asset_id".to_string(), asset_id.to_string()),
            ("title".to_string(), title.to_string()),
        ]),
        anchors: Vec::new(),
        provenance: LedgerRef {
            seq: 0,
            hash: [0; 32],
        },
        flags: CxFlags::default(),
    }
}

fn base_slots() -> BTreeMap<SlotId, Vec<f32>> {
    BTreeMap::from([
        (SlotId::new(1), vec![1.0, 0.0]),
        (SlotId::new(2), vec![0.0, 1.0]),
    ])
}

fn boundary_slots() -> BTreeMap<SlotId, Vec<f32>> {
    BTreeMap::from([
        (SlotId::new(1), vec![0.8, 0.6]),
        (SlotId::new(2), vec![0.6, 0.8]),
    ])
}

fn unique_slots() -> BTreeMap<SlotId, Vec<f32>> {
    BTreeMap::from([
        (SlotId::new(1), vec![-1.0, 0.0]),
        (SlotId::new(2), vec![0.0, -1.0]),
    ])
}

fn raw_state(vault: &AsterVault) -> Value {
    json!({
        "snapshot": vault.latest_seq(),
        "base_rows": raw_rows(vault, ColumnFamily::Base),
        "graph_rows": raw_rows(vault, ColumnFamily::Graph),
    })
}

fn raw_rows(vault: &AsterVault, cf: ColumnFamily) -> Value {
    let rows = vault.scan_cf_at(vault.latest_seq(), cf).unwrap();
    json!({
        "row_count": rows.len(),
        "rows": rows.into_iter().map(|(key, value)| {
            json!({
                "key_hex": hex(&key),
                "value_hex": hex(&value),
                "value_json": serde_json::from_slice::<Value>(&value).ok(),
            })
        }).collect::<Vec<_>>()
    })
}

fn physical_files(root: &Path) -> Vec<Value> {
    let mut files = Vec::new();
    collect_files(&root.join("cf").join("graph"), &mut files);
    collect_files(&root.join("wal"), &mut files);
    files
}

fn collect_files(dir: &Path, files: &mut Vec<Value>) {
    if !dir.exists() {
        return;
    }
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_files(&path, files);
        } else {
            let bytes = fs::read(&path).unwrap();
            files.push(json!({
                "path": path.display().to_string(),
                "bytes": bytes.len(),
                "blake3": blake3::hash(&bytes).to_hex().to_string(),
            }));
        }
    }
}

fn write_json(path: &Path, value: &Value) {
    fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
}

fn write_blake3_manifest(root: &Path, paths: &[PathBuf]) {
    let mut manifest = String::new();
    for path in paths {
        let bytes = fs::read(path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy();
        manifest.push_str(&format!("{}  {name}\n", blake3::hash(&bytes).to_hex()));
    }
    fs::write(root.join("BLAKE3SUMS.txt"), manifest).unwrap();
}

fn reset_dir(path: &Path) {
    if path.exists() {
        fs::remove_dir_all(path).unwrap();
    }
    fs::create_dir_all(path).unwrap();
}

fn fsv_root() -> (PathBuf, bool) {
    std::env::var_os("CALYX_ISSUE1190_FSV_ROOT")
        .map(|path| (PathBuf::from(path), true))
        .unwrap_or_else(|| {
            (
                std::env::temp_dir().join(format!(
                    "calyx-issue1190-content-graph-{}",
                    std::process::id()
                )),
                false,
            )
        })
}

fn cx(seed: u8) -> CxId {
    CxId::from_bytes([seed; 16])
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
