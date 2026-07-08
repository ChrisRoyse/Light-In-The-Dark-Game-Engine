use std::fs;
use std::path::Path;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::plain_graph::PlainGraph;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{CxId, FixedClock, VaultId};
use calyx_ledger::decode;
use calyx_oracle::{
    MECHANICS_CONSEQUENCE_TREE_KEY_PREFIX, MechanicsButterflyConfig, MechanicsInfluenceEdge,
    MechanicsIntervention, MechanicsNodeProps, OracleError,
};
use serde::Serialize;
use serde_json::{Value, json};

pub const CREATED_AT: u64 = 1_406_000;
pub const COLLECTION: &str = "issue1406-mechanics";
pub const DOMAIN: &str = "issue1406-design-preview";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct AggregateState {
    pub graph_rows: usize,
    pub preview_rows: usize,
    pub ledger_rows: usize,
}

pub fn create_vault(root: &Path) -> AsterVault<FixedClock> {
    reset_path(root);
    fs::create_dir_all(root).unwrap();
    AsterVault::new_durable_with_clock(
        root.join("vault"),
        vault_id(),
        b"issue1406-mechanics-butterfly".to_vec(),
        VaultOptions::default(),
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1406 vault")
}

pub fn config() -> MechanicsButterflyConfig {
    let mut config = MechanicsButterflyConfig::new(
        COLLECTION,
        DOMAIN.into(),
        MechanicsIntervention {
            root_mechanic: weapon_damage(),
            field: "damage".to_string(),
            delta: 5.0,
            confidence: 0.95,
        },
    );
    config.max_edges = 16;
    config
}

pub fn seed_happy_graph(vault: &AsterVault<FixedClock>) {
    let graph = PlainGraph::new(vault, COLLECTION).unwrap();
    put_node(
        &graph,
        weapon_damage(),
        "weapon_damage",
        "stat",
        "Weapon Damage",
    );
    put_node(
        &graph,
        enemy_ttk(),
        "enemy_ttk",
        "metric",
        "Enemy Time To Kill",
    );
    put_node(&graph, xp_curve(), "xp_curve", "reward", "XP Curve");
    put_node(
        &graph,
        ammo_economy(),
        "ammo_economy",
        "resource",
        "Ammo Economy",
    );
    put_edge(
        &graph,
        weapon_damage(),
        enemy_ttk(),
        influence(
            "damage",
            "time_to_kill",
            -0.2,
            0.0,
            0.90,
            true,
            "higher weapon damage lowers enemy time-to-kill",
        ),
    );
    put_edge(
        &graph,
        enemy_ttk(),
        xp_curve(),
        influence(
            "time_to_kill",
            "xp_per_minute",
            -0.5,
            0.0,
            0.80,
            true,
            "faster kills raise XP per minute",
        ),
    );
    put_edge(
        &graph,
        weapon_damage(),
        ammo_economy(),
        influence(
            "damage",
            "ammo_pressure",
            0.3,
            0.1,
            0.75,
            true,
            "damage changes alter ammo pressure through encounter pacing",
        ),
    );
    put_edge(
        &graph,
        xp_curve(),
        weapon_damage(),
        influence(
            "xp_per_minute",
            "damage",
            0.1,
            0.0,
            0.60,
            true,
            "cycle edge proves the butterfly traversal does not revisit roots",
        ),
    );
    vault.flush().unwrap();
}

pub fn seed_malformed_edge_graph(vault: &AsterVault<FixedClock>) {
    let graph = PlainGraph::new(vault, COLLECTION).unwrap();
    put_node(
        &graph,
        weapon_damage(),
        "weapon_damage",
        "stat",
        "Weapon Damage",
    );
    put_node(
        &graph,
        enemy_ttk(),
        "enemy_ttk",
        "metric",
        "Enemy Time To Kill",
    );
    graph
        .put_edge(
            weapon_damage(),
            calyx_oracle::MECHANICS_EFFECT_EDGE_TYPE,
            enemy_ttk(),
            b"not-json",
        )
        .unwrap();
    vault.flush().unwrap();
}

pub fn seed_no_outgoing_graph(vault: &AsterVault<FixedClock>) {
    let graph = PlainGraph::new(vault, COLLECTION).unwrap();
    put_node(
        &graph,
        weapon_damage(),
        "weapon_damage",
        "stat",
        "Weapon Damage",
    );
    vault.flush().unwrap();
}

pub fn seed_ungrounded_edge_graph(vault: &AsterVault<FixedClock>) {
    let graph = PlainGraph::new(vault, COLLECTION).unwrap();
    put_node(
        &graph,
        weapon_damage(),
        "weapon_damage",
        "stat",
        "Weapon Damage",
    );
    put_node(
        &graph,
        enemy_ttk(),
        "enemy_ttk",
        "metric",
        "Enemy Time To Kill",
    );
    put_edge(
        &graph,
        weapon_damage(),
        enemy_ttk(),
        influence(
            "damage",
            "time_to_kill",
            -0.2,
            0.0,
            0.90,
            false,
            "ungrounded influence must fail closed",
        ),
    );
    vault.flush().unwrap();
}

pub fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        graph_rows: scan_count(vault, snapshot, ColumnFamily::Graph),
        preview_rows: raw_preview_rows(vault).len(),
        ledger_rows: scan_count(vault, snapshot, ColumnFamily::Ledger),
    }
}

pub fn raw_preview_rows(vault: &AsterVault<FixedClock>) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Graph)
        .unwrap()
        .into_iter()
        .filter(|(key, _)| key.starts_with(MECHANICS_CONSEQUENCE_TREE_KEY_PREFIX))
        .map(|(key, value)| {
            let row: calyx_oracle::MechanicsButterflyRow =
                serde_json::from_slice(&value).expect("decode mechanics butterfly row");
            json!({
                "key_hex": hex(&key),
                "value_hex": hex(&value),
                "key_blake3": blake3::hash(&key).to_hex().to_string(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value_len": value.len(),
                "decoded": row,
            })
        })
        .collect()
}

pub fn raw_ledger_rows(vault: &AsterVault<FixedClock>) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Ledger)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            let entry = decode(&value).expect("decode ledger row");
            let payload: Value = serde_json::from_slice(&entry.payload).expect("ledger json");
            json!({
                "key_hex": hex(&key),
                "value_hex": hex(&value),
                "key_blake3": blake3::hash(&key).to_hex().to_string(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value_len": value.len(),
                "seq": entry.seq,
                "kind": entry.kind.as_str(),
                "actor": format!("{:?}", entry.actor),
                "subject": format!("{:?}", entry.subject),
                "payload": payload,
                "entry_hash_hex": hex(&entry.entry_hash),
                "hash_verified": entry.verify(),
            })
        })
        .collect()
}

pub fn source_graph_summary(vault: &AsterVault<FixedClock>) -> Value {
    let rows = vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Graph)
        .unwrap()
        .into_iter()
        .filter(|(key, _)| !key.starts_with(MECHANICS_CONSEQUENCE_TREE_KEY_PREFIX))
        .map(|(key, value)| {
            json!({
                "key_hex": hex(&key),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value_len": value.len(),
            })
        })
        .collect::<Vec<_>>();
    json!({
        "row_count": rows.len(),
        "rows": rows,
    })
}

pub fn edge_json(before: AggregateState, after: AggregateState, error: OracleError) -> Value {
    json!({
        "before": before,
        "after": after,
        "error_code": error.code(),
        "error_message": error.to_string(),
    })
}

pub fn assert_edge_preserved(edge: &Value, code: &str) {
    assert_eq!(edge["error_code"], code);
    assert_eq!(edge["before"], edge["after"]);
}

fn put_node(
    graph: &PlainGraph<'_, FixedClock>,
    node: CxId,
    mechanic_id: &str,
    kind: &str,
    label: &str,
) {
    let props = MechanicsNodeProps {
        mechanic_id: mechanic_id.to_string(),
        kind: kind.to_string(),
        label: label.to_string(),
    };
    graph
        .put_node(node, &serde_json::to_vec(&props).unwrap())
        .unwrap();
}

fn put_edge(
    graph: &PlainGraph<'_, FixedClock>,
    src: CxId,
    dst: CxId,
    edge: MechanicsInfluenceEdge,
) {
    graph
        .put_edge(
            src,
            calyx_oracle::MECHANICS_EFFECT_EDGE_TYPE,
            dst,
            &serde_json::to_vec(&edge).unwrap(),
        )
        .unwrap();
}

fn influence(
    source_field: &str,
    target_field: &str,
    multiplier: f32,
    additive_delta: f32,
    confidence: f32,
    grounded: bool,
    rationale: &str,
) -> MechanicsInfluenceEdge {
    MechanicsInfluenceEdge {
        source_field: source_field.to_string(),
        target_field: target_field.to_string(),
        multiplier,
        additive_delta,
        confidence,
        grounded,
        rationale: rationale.to_string(),
    }
}

fn weapon_damage() -> CxId {
    cx(1)
}

fn enemy_ttk() -> CxId {
    cx(2)
}

fn xp_curve() -> CxId {
    cx(3)
}

fn ammo_economy() -> CxId {
    cx(4)
}

fn cx(seed: u8) -> CxId {
    CxId::from_bytes([seed; 16])
}

fn scan_count(vault: &AsterVault<FixedClock>, snapshot: u64, cf: ColumnFamily) -> usize {
    vault.scan_cf_at(snapshot, cf).unwrap().len()
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn reset_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1406_mechanics_butterfly")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1406 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("failed to reset issue1406 path {}: {error}", path.display()),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
