use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{CxId, Modality, SlotId, SlotVector, VaultId};
use calyx_sextant::{
    GlobalSearchDocument, GlobalSearchEntityKind, GlobalSearchIndex, GlobalSearchQuery,
};
use serde_json::{Value, json};

pub(super) fn known_corpus() -> Vec<GlobalSearchDocument> {
    vec![
        doc(
            "unit_ember_sunspire_mage",
            "Ember Sunspire Mage",
            "Playable fire mage unit guarding the sunspire gate with ember wards.",
            GlobalSearchEntityKind::Unit,
            Modality::Mixed,
            &[(9, [1.0, 0.0, 0.0, 0.0])],
        ),
        doc(
            "quest_defend_sunspire_gate",
            "Defend the Sunspire Gate",
            "Quest where the player protects the gate and coordinates with ember mages.",
            GlobalSearchEntityKind::Quest,
            Modality::Text,
            &[(9, [0.94, 0.06, 0.0, 0.0])],
        ),
        doc(
            "item_frost_lantern",
            "Frost Lantern",
            "Inventory item that chills nearby ruins and reveals moonlit paths.",
            GlobalSearchEntityKind::Item,
            Modality::Structured,
            &[(9, [0.0, 1.0, 0.0, 0.0])],
        ),
        doc(
            "lore_river_dynasty",
            "River Dynasty Lore",
            "Lore entry about ancient river rulers, trade songs, and flooded archives.",
            GlobalSearchEntityKind::Lore,
            Modality::Text,
            &[(9, [0.0, 0.0, 1.0, 0.0])],
        ),
        doc(
            "asset_sunspire_gate_concept",
            "Sunspire Gate Concept Art",
            "Image asset showing the bright gate, ember sigils, and golden stone.",
            GlobalSearchEntityKind::Image,
            Modality::Image,
            &[(10, [1.0, 0.0, 0.0, 0.0])],
        ),
        doc(
            "audio_sunspire_chime",
            "Sunspire Gate Chime",
            "Audio cue with bell chimes that plays near the sunspire gate.",
            GlobalSearchEntityKind::Audio,
            Modality::Audio,
            &[(11, [1.0, 0.0, 0.0, 0.0])],
        ),
    ]
}

fn doc(
    id: &str,
    title: &str,
    body: &str,
    entity_kind: GlobalSearchEntityKind,
    modality: Modality,
    slots: &[(u16, [f32; 4])],
) -> GlobalSearchDocument {
    GlobalSearchDocument {
        document_id: id.to_string(),
        title: title.to_string(),
        body: body.to_string(),
        entity_kind,
        modality,
        slots: slots
            .iter()
            .map(|(slot, values)| (SlotId::new(*slot), dense(*values)))
            .collect(),
        tags: vec!["issue1189".to_string(), "editor-global-search".to_string()],
        source_uri: Some(format!("fsv://issue1189/{id}")),
    }
}

pub(super) fn meaning_query() -> GlobalSearchQuery {
    let mut vectors = BTreeMap::new();
    vectors.insert(SlotId::new(9), dense([1.0, 0.0, 0.0, 0.0]));
    GlobalSearchQuery {
        query_id: "meaning-sunspire-mage".to_string(),
        text: "sunspire ember mage gate".to_string(),
        slots: vec![SlotId::new(8), SlotId::new(9)],
        vectors,
        example_cx_id: None,
        k: 3,
        min_score: 0.0,
        explain: true,
    }
}

pub(super) fn cross_modal_query() -> GlobalSearchQuery {
    let mut vectors = BTreeMap::new();
    vectors.insert(SlotId::new(10), dense([1.0, 0.0, 0.0, 0.0]));
    GlobalSearchQuery {
        query_id: "text-to-image-sunspire".to_string(),
        text: "show me the sunspire gate image".to_string(),
        slots: vec![SlotId::new(10)],
        vectors,
        example_cx_id: None,
        k: 2,
        min_score: 0.99,
        explain: true,
    }
}

pub(super) fn by_example_query(example: CxId) -> GlobalSearchQuery {
    GlobalSearchQuery {
        query_id: "by-example-image".to_string(),
        text: String::new(),
        slots: vec![SlotId::new(10)],
        vectors: BTreeMap::new(),
        example_cx_id: Some(example),
        k: 2,
        min_score: 0.99,
        explain: true,
    }
}

pub(super) fn max_k_query(k: usize) -> GlobalSearchQuery {
    let mut vectors = BTreeMap::new();
    vectors.insert(SlotId::new(9), dense([1.0, 0.0, 0.0, 0.0]));
    GlobalSearchQuery {
        query_id: "max-k-boundary".to_string(),
        text: "sunspire gate".to_string(),
        slots: vec![SlotId::new(9)],
        vectors,
        example_cx_id: None,
        k,
        min_score: -1.0,
        explain: false,
    }
}

pub(super) fn ood_query() -> GlobalSearchQuery {
    let mut vectors = BTreeMap::new();
    vectors.insert(SlotId::new(10), dense([0.0, 0.0, 0.0, 1.0]));
    GlobalSearchQuery {
        query_id: "ood-image-query".to_string(),
        text: "unknown void biome screenshot".to_string(),
        slots: vec![SlotId::new(10)],
        vectors,
        example_cx_id: None,
        k: 2,
        min_score: 0.99,
        explain: true,
    }
}

pub(super) fn invalid_missing_vector_query() -> GlobalSearchQuery {
    GlobalSearchQuery {
        query_id: "invalid-missing-vector".to_string(),
        text: "semantic query without a vector".to_string(),
        slots: vec![SlotId::new(9)],
        vectors: BTreeMap::new(),
        example_cx_id: None,
        k: 1,
        min_score: 0.0,
        explain: true,
    }
}

pub(super) fn over_limit_query(k: usize) -> GlobalSearchQuery {
    let mut query = max_k_query(k);
    query.query_id = "over-limit-k".to_string();
    query
}

pub(super) fn dense(data: [f32; 4]) -> SlotVector {
    SlotVector::Dense {
        dim: 4,
        data: data.to_vec(),
    }
}

pub(super) fn durable_vault(dir: &Path) -> AsterVault {
    AsterVault::new_durable(
        dir,
        vault_id(),
        b"issue1189-global-search",
        VaultOptions::default(),
    )
    .expect("durable vault")
}

pub(super) fn fsv_root() -> PathBuf {
    std::env::var("CALYX_ISSUE1189_FSV_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::temp_dir().join(format!(
                "calyx-issue1189-global-search-{}",
                std::process::id()
            ))
        })
}

pub(super) fn raw_state(vault: &AsterVault) -> Value {
    let seq = vault.latest_seq();
    json!({
        "seq": seq,
        "base_rows": vault.scan_cf_at(seq, ColumnFamily::Base).unwrap().len(),
        "graph_rows": vault.scan_cf_at(seq, ColumnFamily::Graph).unwrap().len(),
        "slot_08_text_rows": vault.scan_cf_at(seq, ColumnFamily::slot(SlotId::new(8))).unwrap().len(),
        "slot_09_semantic_rows": vault.scan_cf_at(seq, ColumnFamily::slot(SlotId::new(9))).unwrap().len(),
        "slot_10_image_rows": vault.scan_cf_at(seq, ColumnFamily::slot(SlotId::new(10))).unwrap().len(),
        "slot_11_audio_rows": vault.scan_cf_at(seq, ColumnFamily::slot(SlotId::new(11))).unwrap().len(),
    })
}

pub(super) fn graph_ledgers(vault: &AsterVault) -> Vec<Value> {
    let seq = vault.latest_seq();
    vault
        .scan_cf_at(seq, ColumnFamily::Graph)
        .unwrap()
        .into_iter()
        .filter_map(|(key, value)| {
            let json = serde_json::from_slice::<Value>(&value).ok()?;
            Some(json!({
                "key_hex": hex_preview(&key),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value": json,
            }))
        })
        .collect()
}

pub(super) fn ledger_has_status(vault: &AsterVault, query_id: &str, status: &str) -> bool {
    graph_ledgers(vault).iter().any(|row| {
        row.pointer("/value/query_id") == Some(&json!(query_id))
            && row.pointer("/value/status") == Some(&json!(status))
    })
}

pub(super) fn hit_docs(report: &calyx_sextant::GlobalSearchReport) -> Vec<Value> {
    report
        .hit_documents
        .iter()
        .map(|doc| {
            json!({
                "ranked_cx_id": doc.cx_id,
                "document_id": doc.document_id,
                "title": doc.title,
                "entity_kind": doc.entity_kind,
                "modality": doc.modality,
            })
        })
        .collect()
}

pub(super) fn cx_for_document(index: &GlobalSearchIndex, document_id: &str) -> CxId {
    index
        .documents()
        .values()
        .find(|doc| doc.document_id == document_id)
        .expect("document exists")
        .cx_id
}

pub(super) fn reset_dir(root: &Path) {
    let _ = fs::remove_dir_all(root);
    fs::create_dir_all(root).expect("create fsv root");
}

pub(super) fn write_json(path: &Path, value: &Value) {
    fs::write(path, serde_json::to_vec_pretty(value).unwrap()).expect("write json");
}

pub(super) fn write_blake3_sums(root: &Path) {
    let mut files = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .collect::<Vec<_>>();
    files.sort();
    let mut out = String::new();
    for path in files {
        if path.file_name().and_then(|name| name.to_str()) == Some("BLAKE3SUMS.txt") {
            continue;
        }
        let bytes = fs::read(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy();
        out.push_str(&format!("{}  {name}\n", blake3::hash(&bytes).to_hex()));
    }
    fs::write(root.join("BLAKE3SUMS.txt"), out).expect("write blake3 sums");
}

pub(super) fn compact(value: &Value) -> String {
    serde_json::to_string(value).unwrap()
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FVS".parse().unwrap()
}

fn hex_preview(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take(24)
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join("")
}
