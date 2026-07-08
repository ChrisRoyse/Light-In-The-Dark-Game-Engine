use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::cf::ColumnFamily;
use calyx_aster::plain_graph::PlainGraph;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{FixedClock, Panel, VaultId};
use calyx_loom::{
    STRUCTURED_ENTITY_ASSOC_EDGE_TYPE, StructuredEntityAssocDomain,
    decode_structured_entity_assoc_edge,
};
use calyx_registry::{
    IngestMicrobatchController, ingest_structured_records, materialize_panel_template,
};
use serde_json::json;

#[path = "game_domain_records.rs"]
mod game_domain_records;

use game_domain_records::game_domain_fixtures;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const CREATED_AT: u64 = 1_387_000;

#[derive(Debug)]
pub struct PreparedDomain {
    pub domain: &'static str,
    pub panel: Panel,
    pub ids: Vec<calyx_core::CxId>,
    pub measured_slot_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct AggregateState {
    pub base_rows: usize,
    pub ledger_rows: usize,
    pub xterm_rows: usize,
    pub graph_rows: usize,
}

pub fn prepared_all_domains(vault: &AsterVault<FixedClock>) -> Vec<PreparedDomain> {
    game_domain_fixtures()
        .iter()
        .enumerate()
        .map(|(idx, fixture)| prepared_domain(vault, idx, fixture))
        .collect()
}

pub fn prepared_unit_domain(root: &Path) -> (AsterVault<FixedClock>, Vec<PreparedDomain>) {
    reset_issue1387_path(root);
    fs::create_dir_all(root).unwrap();
    let vault = create_vault(&root.join("vault"));
    let fixture = game_domain_fixtures()
        .into_iter()
        .find(|fixture| fixture.domain == "game-unit-default")
        .unwrap();
    let domain = prepared_domain(&vault, 0, &fixture);
    (vault, vec![domain])
}

pub fn domain_inputs(domains: &[PreparedDomain]) -> Vec<StructuredEntityAssocDomain<'_>> {
    domains
        .iter()
        .map(|domain| StructuredEntityAssocDomain {
            domain: domain.domain,
            panel: &domain.panel,
            cx_ids: &domain.ids,
        })
        .collect()
}

pub fn all_cx_ids(domains: &[PreparedDomain]) -> BTreeSet<calyx_core::CxId> {
    domains
        .iter()
        .flat_map(|domain| domain.ids.iter().copied())
        .collect()
}

pub fn neighbor_readbacks(
    vault: &AsterVault<FixedClock>,
    plain: &PlainGraph<'_, FixedClock>,
    snapshot: u64,
    cx_ids: &BTreeSet<calyx_core::CxId>,
) -> Vec<(
    calyx_core::CxId,
    Vec<calyx_loom::StructuredEntityAssocReportEdge>,
)> {
    cx_ids
        .iter()
        .map(|cx_id| {
            let rows = plain
                .out_neighbors(
                    snapshot,
                    *cx_id,
                    Some(STRUCTURED_ENTITY_ASSOC_EDGE_TYPE),
                    16,
                )
                .unwrap();
            let decoded = rows
                .iter()
                .map(|row| {
                    let direct = vault
                        .read_cf_at(
                            snapshot,
                            ColumnFamily::Graph,
                            &plain
                                .edge_out_key(row.src, STRUCTURED_ENTITY_ASSOC_EDGE_TYPE, row.dst)
                                .unwrap(),
                        )
                        .unwrap()
                        .unwrap();
                    assert_eq!(direct, row.value);
                    decode_structured_entity_assoc_edge(&direct).unwrap()
                })
                .collect::<Vec<_>>();
            (*cx_id, decoded)
        })
        .collect()
}

pub fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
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

pub fn create_vault(vault_dir: &Path) -> AsterVault<FixedClock> {
    reset_issue1387_path(vault_dir);
    AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue1387-entity-assoc-graph".to_vec(),
        VaultOptions::default(),
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1387 vault")
}

pub fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1387_entity_assoc_graph").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

pub fn reset_issue1387_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1387_entity_assoc_graph")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1387 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!(
            "failed to reset issue1387 fsv path {}: {error}",
            path.display()
        ),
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

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FC4".parse().unwrap()
}
