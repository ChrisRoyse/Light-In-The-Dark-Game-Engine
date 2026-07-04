use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{FixedClock, Panel, SlotId, SlotState, VaultId};
use calyx_loom::{BlindSpotObservation, Severity};
use calyx_registry::{
    IngestMicrobatchController, ingest_structured_records, materialize_panel_template,
};
use serde_json::json;

#[path = "game_domain_records.rs"]
mod game_domain_records;

use game_domain_records::game_domain_fixtures;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const CREATED_AT: u64 = 1_389_000;

#[derive(Debug)]
pub struct PreparedDomain {
    pub domain: &'static str,
    pub panel: Panel,
    pub ids: Vec<calyx_core::CxId>,
    pub measured_slot_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct AggregateState {
    pub latest_seq: u64,
    pub base_rows: usize,
    pub ledger_rows: usize,
    pub xterm_rows: usize,
    pub graph_rows: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct PhysicalStats {
    pub files: usize,
    pub bytes: u64,
}

pub fn prepared_all_domains(vault: &AsterVault<FixedClock>) -> Vec<PreparedDomain> {
    game_domain_fixtures()
        .iter()
        .enumerate()
        .map(|(idx, fixture)| prepared_domain(vault, idx, fixture))
        .collect()
}

pub fn prepared_unit_vault(root: &Path) -> (AsterVault<FixedClock>, PreparedDomain) {
    reset_issue1389_path(root);
    fs::create_dir_all(root).unwrap();
    let vault = create_vault(&root.join("vault"));
    let fixture = game_domain_fixtures()
        .into_iter()
        .find(|fixture| fixture.domain == "game-unit-default")
        .unwrap();
    let domain = prepared_domain(&vault, 0, &fixture);
    (vault, domain)
}

pub fn observation(
    domain: &PreparedDomain,
    label: &str,
    lens_a_similarity: f32,
    lens_b_neighbor_mean: f32,
) -> BlindSpotObservation {
    let slots = active_slots(&domain.panel);
    assert!(
        slots.len() >= 2,
        "fixture {} should have at least two active slots",
        domain.domain
    );
    BlindSpotObservation {
        label: label.to_string(),
        cx_id: domain.ids[0],
        a: slots[0],
        b: slots[1],
        lens_a_similarity,
        lens_b_neighbor_mean,
    }
}

pub fn active_slots(panel: &Panel) -> Vec<SlotId> {
    panel
        .slots
        .iter()
        .filter(|slot| slot.state == SlotState::Active)
        .map(|slot| slot.slot_id)
        .collect()
}

pub fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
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
        xterm_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::XTerm)
            .unwrap()
            .len(),
        graph_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Graph)
            .unwrap()
            .len(),
    }
}

pub fn edge_json(
    before: AggregateState,
    after: AggregateState,
    error: calyx_core::CalyxError,
) -> serde_json::Value {
    json!({
        "before": before,
        "after": after,
        "error_code": error.code,
        "error_message": error.message,
        "error_remediation": error.remediation,
    })
}

pub fn assert_edge_preserved(edge: &serde_json::Value, code: &str) {
    assert_eq!(edge["error_code"], code);
    assert_eq!(edge["before"], edge["after"]);
}

pub fn row_hashes(rows: &[(Vec<u8>, Vec<u8>)]) -> Vec<serde_json::Value> {
    rows.iter()
        .map(|(key, value)| {
            json!({
                "key_blake3": hex(blake3::hash(key).as_bytes()),
                "value_blake3": hex(blake3::hash(value).as_bytes()),
                "value_bytes": value.len(),
            })
        })
        .collect()
}

pub fn physical_stats(root: &Path) -> PhysicalStats {
    let mut stats = PhysicalStats { files: 0, bytes: 0 };
    physical_stats_inner(root, &mut stats);
    stats
}

pub fn create_vault(vault_dir: &Path) -> AsterVault<FixedClock> {
    reset_issue1389_path(vault_dir);
    AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue1389-blind-spot".to_vec(),
        VaultOptions::default(),
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1389 vault")
}

pub fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1389_blind_spot").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

pub fn reset_issue1389_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1389_blind_spot")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1389 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!(
            "failed to reset issue1389 fsv path {}: {error}",
            path.display()
        ),
    }
}

pub fn severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Low => "low",
        Severity::Medium => "medium",
        Severity::High => "high",
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn prepared_domain(
    vault: &AsterVault<FixedClock>,
    idx: usize,
    fixture: &game_domain_records::GameDomainFixture,
) -> PreparedDomain {
    let materialized =
        materialize_panel_template(&(fixture.template)(), CREATED_AT + idx as u64).unwrap();
    let commit = ingest_structured_records(
        vault,
        &materialized.panel,
        &materialized.registry,
        &(fixture.records)(),
        &IngestMicrobatchController::default(),
        CREATED_AT + 100 + idx as u64,
    )
    .unwrap();
    PreparedDomain {
        domain: fixture.domain,
        panel: materialized.panel,
        ids: commit.ids,
        measured_slot_count: commit.measured_slot_count,
    }
}

fn physical_stats_inner(root: &Path, stats: &mut PhysicalStats) {
    for entry in fs::read_dir(root).unwrap() {
        let entry = entry.unwrap();
        let metadata = entry.metadata().unwrap();
        if metadata.is_dir() {
            physical_stats_inner(&entry.path(), stats);
        } else {
            stats.files += 1;
            stats.bytes += metadata.len();
        }
    }
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FC4".parse().unwrap()
}
