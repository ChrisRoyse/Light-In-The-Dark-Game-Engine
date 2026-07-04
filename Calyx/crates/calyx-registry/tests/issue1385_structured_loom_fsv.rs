use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{FixedClock, Panel, SlotId, SlotKey, SlotState, VaultId};
use calyx_loom::{
    CALYX_LOOM_DOMAIN_INVALID, CALYX_LOOM_SLOT_MISSING, StructuredDomainLoomConfig,
    decode_structured_domain_loom_report, materialize_structured_domain_loom,
    structured_loom_report_key,
};
use calyx_registry::{
    IngestMicrobatchController, ingest_structured_records, materialize_panel_template,
};
use serde_json::json;

#[path = "support/game_domain_records.rs"]
mod game_domain_records;

use game_domain_records::game_domain_fixtures;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const CREATED_AT: u64 = 1_385_000;

#[test]
fn issue1385_structured_game_loom_persists_xterms_and_reports_fsv() {
    let root = fsv_root();
    reset_issue1385_path(&root);
    fs::create_dir_all(&root).expect("create issue1385 fsv root");

    let happy = happy_all_game_domains(&root.join("happy-all-game-domains"));
    let empty_domain = edge_empty_domain(&root.join("edge-empty-domain"));
    let single_slot = edge_single_active_slot(&root.join("edge-single-active-slot"));
    let missing_slot = edge_missing_slot_vector(&root.join("edge-missing-slot-vector"));
    let bad_config = edge_invalid_sketch_dim(&root.join("edge-invalid-sketch-dim"));

    let readback = json!({
        "issue": 1385,
        "source_of_truth": "Aster durable XTerm CF rows, Graph CF structured-domain AbundanceReport rows, Ledger CF rows, and decoded report bytes read back after each Loom commit",
        "happy": happy,
        "edges": {
            "empty_domain": empty_domain,
            "single_active_slot": single_slot,
            "missing_slot_vector": missing_slot,
            "invalid_sketch_dim": bad_config,
        },
    });
    let readback_path = root.join("issue1385-structured-loom-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    assert_eq!(readback["happy"]["domains"].as_array().unwrap().len(), 7);
    assert_eq!(readback["happy"]["after"]["graph_rows"], 7);
    assert_eq!(
        readback["happy"]["after"]["xterm_rows"],
        readback["happy"]["expected_total_xterm_rows"]
    );
    for domain in readback["happy"]["domains"].as_array().unwrap() {
        assert_eq!(domain["decoded_report_matches_committed"], true);
        assert_eq!(domain["report_readback_exists"], true);
        assert_eq!(domain["xterm_readback_exists"], true);
        assert_eq!(
            domain["report"]["physical_xterm_rows"],
            domain["expected_physical_xterm_rows"]
        );
        assert_eq!(
            domain["report"]["dda_signals_per_constellation"],
            domain["expected_dda_signals_per_constellation"]
        );
        for kind in ["agreement", "delta", "interaction", "concat"] {
            assert_eq!(
                domain["report"]["xterm_kind_counts"][kind],
                domain["expected_kind_count"]
            );
        }
    }
    assert_edge_preserved(
        &readback["edges"]["empty_domain"],
        CALYX_LOOM_DOMAIN_INVALID,
    );
    assert_edge_preserved(
        &readback["edges"]["single_active_slot"],
        CALYX_LOOM_DOMAIN_INVALID,
    );
    assert_edge_preserved(
        &readback["edges"]["missing_slot_vector"],
        CALYX_LOOM_SLOT_MISSING,
    );
    assert_edge_preserved(
        &readback["edges"]["invalid_sketch_dim"],
        CALYX_LOOM_DOMAIN_INVALID,
    );

    println!("ISSUE1385_FSV_ROOT={}", root.display());
    println!("ISSUE1385_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());
}

fn happy_all_game_domains(root: &Path) -> serde_json::Value {
    reset_issue1385_path(root);
    fs::create_dir_all(root).unwrap();
    let vault = create_vault(&root.join("vault"));
    let before = aggregate_state(&vault);
    let mut domains = Vec::new();
    let mut expected_total_xterm_rows = 0usize;
    let mut expected_total_ledger_rows = 0usize;

    for (idx, fixture) in game_domain_fixtures().iter().enumerate() {
        let materialized =
            materialize_panel_template(&(fixture.template)(), CREATED_AT + idx as u64).unwrap();
        let records = (fixture.records)();
        let commit = ingest_structured_records(
            &vault,
            &materialized.panel,
            &materialized.registry,
            &records,
            &IngestMicrobatchController::default(),
            CREATED_AT + 100 + idx as u64,
        )
        .unwrap();
        let config = StructuredDomainLoomConfig {
            slot_sketch_dim: 16,
            ..StructuredDomainLoomConfig::default()
        };
        let loom = materialize_structured_domain_loom(
            &vault,
            fixture.domain,
            &materialized.panel,
            &commit.ids,
            config,
        )
        .unwrap();
        let report_key = structured_loom_report_key(fixture.domain, materialized.panel.version)
            .expect("report key");
        let report_row = vault
            .read_cf_at(loom.committed_seq, ColumnFamily::Graph, &report_key)
            .unwrap();
        let decoded = decode_structured_domain_loom_report(report_row.as_ref().unwrap()).unwrap();
        let pair_count = loom.report.c_n2_upper_bound;
        let expected_physical_xterm_rows =
            pair_count * loom.report.n_constellations * loom.report.cross_term_kind_count;
        expected_total_xterm_rows += expected_physical_xterm_rows;
        expected_total_ledger_rows += 2;
        domains.push(json!({
            "domain": fixture.domain,
            "ingest_ids": commit.ids,
            "ingest_measured_slots": commit.measured_slot_count,
            "loom_commit": commit_summary(&loom),
            "expected_kind_count": pair_count * loom.report.n_constellations,
            "expected_physical_xterm_rows": expected_physical_xterm_rows,
            "expected_dda_signals_per_constellation": loom.report.n_lenses + pair_count + 1,
            "report_readback_exists": report_row.is_some(),
            "decoded_report_matches_committed": decoded == loom.report,
            "xterm_readback_exists": loom.sample_xterm_key.as_ref().is_some_and(|key| {
                vault.read_cf_at(loom.committed_seq, ColumnFamily::XTerm, key)
                    .unwrap()
                    .is_some()
            }),
            "report_key_blake3": hex(blake3::hash(&report_key).as_bytes()),
            "report": decoded,
        }));
    }
    vault.flush().unwrap();
    let after = aggregate_state(&vault);
    assert_eq!(after.xterm_rows, expected_total_xterm_rows);
    assert_eq!(after.graph_rows, domains.len());
    assert_eq!(
        after.ledger_rows,
        before.ledger_rows + expected_total_ledger_rows
    );

    json!({
        "before": before,
        "after": after,
        "expected_total_xterm_rows": expected_total_xterm_rows,
        "expected_total_ledger_rows": expected_total_ledger_rows,
        "domains": domains,
    })
}

fn edge_empty_domain(root: &Path) -> serde_json::Value {
    let (vault, panel, _ids) = prepared_unit_domain(root);
    let before = aggregate_state(&vault);
    let error = materialize_structured_domain_loom(
        &vault,
        "game-unit-empty",
        &panel,
        &[],
        StructuredDomainLoomConfig::default(),
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_single_active_slot(root: &Path) -> serde_json::Value {
    let (vault, mut panel, ids) = prepared_unit_domain(root);
    for slot in panel.slots.iter_mut().skip(1) {
        slot.state = SlotState::Parked;
    }
    let before = aggregate_state(&vault);
    let error = materialize_structured_domain_loom(
        &vault,
        "game-unit-single-slot",
        &panel,
        &ids,
        StructuredDomainLoomConfig::default(),
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_missing_slot_vector(root: &Path) -> serde_json::Value {
    let (vault, mut panel, ids) = prepared_unit_domain(root);
    let mut extra = panel.slots[0].clone();
    extra.slot_id = SlotId::new(900);
    extra.slot_key = SlotKey::new(extra.slot_id, "issue1385.synthetic_missing_slot");
    extra.state = SlotState::Active;
    panel.slots.push(extra);
    let before = aggregate_state(&vault);
    let error = materialize_structured_domain_loom(
        &vault,
        "game-unit-missing-slot",
        &panel,
        &ids,
        StructuredDomainLoomConfig::default(),
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_invalid_sketch_dim(root: &Path) -> serde_json::Value {
    let (vault, panel, ids) = prepared_unit_domain(root);
    let before = aggregate_state(&vault);
    let error = materialize_structured_domain_loom(
        &vault,
        "game-unit-invalid-config",
        &panel,
        &ids,
        StructuredDomainLoomConfig {
            slot_sketch_dim: 1,
            ..StructuredDomainLoomConfig::default()
        },
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn prepared_unit_domain(root: &Path) -> (AsterVault<FixedClock>, Panel, Vec<calyx_core::CxId>) {
    reset_issue1385_path(root);
    fs::create_dir_all(root).unwrap();
    let vault = create_vault(&root.join("vault"));
    let fixture = game_domain_fixtures()
        .into_iter()
        .find(|fixture| fixture.domain == "game-unit-default")
        .unwrap();
    let materialized = materialize_panel_template(&(fixture.template)(), CREATED_AT).unwrap();
    let commit = ingest_structured_records(
        &vault,
        &materialized.panel,
        &materialized.registry,
        &(fixture.records)(),
        &IngestMicrobatchController::default(),
        CREATED_AT + 1,
    )
    .unwrap();
    (vault, materialized.panel, commit.ids)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
struct AggregateState {
    base_rows: usize,
    ledger_rows: usize,
    xterm_rows: usize,
    graph_rows: usize,
}

fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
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

fn commit_summary(commit: &calyx_loom::StructuredDomainLoomCommit) -> serde_json::Value {
    json!({
        "committed_seq": commit.committed_seq,
        "rows_written": commit.rows_written,
        "xterm_rows_written": commit.xterm_rows_written,
        "report_row_written": commit.report_row_written,
        "verified_xterm_rows": commit.verified_xterm_rows,
        "report_value_blake3": commit.report_value_blake3,
    })
}

fn edge_json(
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

fn assert_edge_preserved(edge: &serde_json::Value, code: &str) {
    assert_eq!(edge["error_code"], code);
    assert_eq!(edge["before"], edge["after"]);
}

fn create_vault(vault_dir: &Path) -> AsterVault<FixedClock> {
    reset_issue1385_path(vault_dir);
    AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue1385-structured-loom".to_vec(),
        VaultOptions::default(),
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1385 vault")
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FC4".parse().unwrap()
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1385_structured_loom").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

fn reset_issue1385_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1385_structured_loom")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1385 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!(
            "failed to reset issue1385 fsv path {}: {error}",
            path.display()
        ),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
