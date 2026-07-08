use std::fs;
use std::path::Path;

use calyx_aster::cf::ColumnFamily;
use calyx_loom::{
    BlindSpotMaterializationConfig, CALYX_LOOM_BLIND_SPOT_EMPTY,
    CALYX_LOOM_BLIND_SPOT_INVALID_CONFIG, CALYX_LOOM_BLIND_SPOT_INVALID_OBSERVATION, Severity,
    blind_spot_alert_key, blind_spot_report_key, decode_blind_spot_alert, decode_blind_spot_report,
    materialize_blind_spot_alerts,
};
use issue1389_blind_spot::{
    active_slots, aggregate_state, assert_edge_preserved, create_vault, edge_json, fsv_root, hex,
    observation, physical_stats, prepared_all_domains, prepared_unit_vault, reset_issue1389_path,
    row_hashes, severity_name,
};
use serde_json::json;

#[path = "support/issue1389_blind_spot.rs"]
mod issue1389_blind_spot;

const REPORT_ID: &str = "issue1389-game-blind-spots";

#[test]
fn issue1389_blind_spot_alerts_persist_graph_and_ledger_fsv() {
    let root = fsv_root();
    reset_issue1389_path(&root);
    fs::create_dir_all(&root).expect("create issue1389 fsv root");

    let happy = happy_game_blind_spots(&root.join("happy-game-blind-spots"));
    let empty = edge_empty_observations(&root.join("edge-empty-observations"));
    let invalid_metric = edge_invalid_metric(&root.join("edge-invalid-metric"));
    let zero_max_alerts = edge_zero_max_alerts(&root.join("edge-zero-max-alerts"));
    let no_alerts = edge_no_alerts(&root.join("edge-no-alerts"));
    let severity_filter = edge_severity_filter_removes_all(&root.join("edge-severity-filter"));

    let readback = json!({
        "issue": 1389,
        "source_of_truth": "Aster Graph CF blind-spot alert/report rows, Ledger CF rows, Base CF rows from real game-domain ingest, and physical vault files read back after commit",
        "happy": happy,
        "edges": {
            "empty_observations": empty,
            "invalid_metric": invalid_metric,
            "zero_max_alerts": zero_max_alerts,
            "no_alerts": no_alerts,
            "severity_filter_removes_all": severity_filter,
        },
    });
    let readback_path = root.join("issue1389-blind-spot-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    assert_eq!(readback["happy"]["after"]["base_rows"], 7);
    assert_eq!(readback["happy"]["alert_count"], 3);
    assert_eq!(readback["happy"]["detected_alert_count"], 3);
    assert_eq!(readback["happy"]["severity_filtered_count"], 0);
    assert_eq!(readback["happy"]["expected_graph_delta"], 4);
    assert_eq!(readback["happy"]["actual_graph_delta"], 4);
    assert_eq!(readback["happy"]["expected_ledger_delta"], 1);
    assert_eq!(readback["happy"]["actual_ledger_delta"], 1);
    assert_eq!(readback["happy"]["report_readback_exists"], true);
    assert_eq!(readback["happy"]["decoded_report_matches_committed"], true);
    assert_eq!(readback["happy"]["all_alert_rows_read_back"], true);
    assert_eq!(readback["happy"]["all_alert_rows_decode"], true);
    assert_eq!(
        readback["happy"]["decoded_severity_order"],
        json!(["high", "medium", "low"])
    );
    assert_edge_preserved(
        &readback["edges"]["empty_observations"],
        CALYX_LOOM_BLIND_SPOT_INVALID_OBSERVATION,
    );
    assert_edge_preserved(
        &readback["edges"]["invalid_metric"],
        CALYX_LOOM_BLIND_SPOT_INVALID_OBSERVATION,
    );
    assert_edge_preserved(
        &readback["edges"]["zero_max_alerts"],
        CALYX_LOOM_BLIND_SPOT_INVALID_CONFIG,
    );
    assert_edge_preserved(&readback["edges"]["no_alerts"], CALYX_LOOM_BLIND_SPOT_EMPTY);
    assert_edge_preserved(
        &readback["edges"]["severity_filter_removes_all"],
        CALYX_LOOM_BLIND_SPOT_EMPTY,
    );

    println!("ISSUE1389_FSV_ROOT={}", root.display());
    println!("ISSUE1389_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());
}

fn happy_game_blind_spots(root: &Path) -> serde_json::Value {
    reset_issue1389_path(root);
    fs::create_dir_all(root).unwrap();
    let vault = create_vault(&root.join("vault"));
    let domains = prepared_all_domains(&vault);
    let before = aggregate_state(&vault);
    let observations = vec![
        observation(&domains[0], "critical-unit-blindspot", 0.98, 0.10),
        observation(&domains[1], "medium-item-blindspot", 0.80, 0.10),
        observation(&domains[2], "low-ability-blindspot", 0.64, 0.10),
        observation(&domains[3], "below-threshold-terrain", 0.55, 0.20),
    ];
    let commit = materialize_blind_spot_alerts(
        &vault,
        &observations,
        BlindSpotMaterializationConfig {
            report_id: REPORT_ID.to_string(),
            min_severity: Severity::Low,
            max_alerts: 8,
        },
    )
    .unwrap();
    vault.flush().unwrap();
    let after = aggregate_state(&vault);
    let expected_graph_delta = commit.report.alert_count + 1;
    let expected_ledger_delta = 1usize;
    let actual_graph_delta = after.graph_rows - before.graph_rows;
    let actual_ledger_delta = after.ledger_rows - before.ledger_rows;

    let report_key = blind_spot_report_key(REPORT_ID).unwrap();
    assert_eq!(report_key, commit.report_key);
    let report_row = vault
        .read_cf_at(commit.committed_seq, ColumnFamily::Graph, &report_key)
        .unwrap();
    let decoded_report = decode_blind_spot_report(report_row.as_ref().unwrap()).unwrap();

    let alert_readbacks = (1..=commit.report.alert_count)
        .map(|rank| {
            let key = blind_spot_alert_key(REPORT_ID, rank).unwrap();
            let row = vault
                .read_cf_at(commit.committed_seq, ColumnFamily::Graph, &key)
                .unwrap();
            let decoded = row
                .as_ref()
                .map(|bytes| decode_blind_spot_alert(bytes).unwrap());
            let expected = &commit.report.alerts[rank - 1];
            json!({
                "rank": rank,
                "key_blake3": hex(blake3::hash(&key).as_bytes()),
                "row_exists": row.is_some(),
                "decoded_matches_committed": decoded.as_ref().is_some_and(|row| row == expected),
                "decoded": decoded,
            })
        })
        .collect::<Vec<_>>();
    let decoded_severity_order = decoded_report
        .alerts
        .iter()
        .map(|row| severity_name(row.alert.severity))
        .collect::<Vec<_>>();
    let ledger_rows = vault
        .scan_cf_at(after.latest_seq, ColumnFamily::Ledger)
        .unwrap();
    let graph_rows = vault
        .scan_cf_at(after.latest_seq, ColumnFamily::Graph)
        .unwrap();
    let physical = physical_stats(&root.join("vault"));

    assert_eq!(actual_graph_delta, expected_graph_delta);
    assert_eq!(actual_ledger_delta, expected_ledger_delta);
    assert_eq!(decoded_report, commit.report);

    json!({
        "before": before,
        "after": after,
        "expected_graph_delta": expected_graph_delta,
        "actual_graph_delta": actual_graph_delta,
        "expected_ledger_delta": expected_ledger_delta,
        "actual_ledger_delta": actual_ledger_delta,
        "report_id": REPORT_ID,
        "committed_seq": commit.committed_seq,
        "rows_written": commit.rows_written,
        "alert_rows_written": commit.alert_rows_written,
        "report_row_written": commit.report_row_written,
        "verified_alert_rows": commit.verified_alert_rows,
        "alert_count": commit.report.alert_count,
        "detected_alert_count": commit.report.detected_alert_count,
        "severity_filtered_count": commit.report.severity_filtered_count,
        "report_key_blake3": hex(blake3::hash(&report_key).as_bytes()),
        "report_value_blake3": commit.report_value_blake3,
        "report_readback_exists": report_row.is_some(),
        "decoded_report_matches_committed": decoded_report == commit.report,
        "all_alert_rows_read_back": alert_readbacks.iter().all(|row| row["row_exists"] == true),
        "all_alert_rows_decode": alert_readbacks.iter().all(|row| row["decoded_matches_committed"] == true),
        "decoded_severity_order": decoded_severity_order,
        "alert_readbacks": alert_readbacks,
        "ledger_row_count": ledger_rows.len(),
        "ledger_row_hashes": row_hashes(&ledger_rows),
        "graph_row_count": graph_rows.len(),
        "graph_row_hashes": row_hashes(&graph_rows),
        "physical_vault": physical,
        "domains": domains.iter().map(|domain| json!({
            "domain": domain.domain,
            "ingest_ids": domain.ids,
            "active_slot_count": active_slots(&domain.panel).len(),
            "measured_slot_count": domain.measured_slot_count,
        })).collect::<Vec<_>>(),
        "report": decoded_report,
    })
}

fn edge_empty_observations(root: &Path) -> serde_json::Value {
    let vault = prepared_unit_vault(root).0;
    let before = aggregate_state(&vault);
    let error =
        materialize_blind_spot_alerts(&vault, &[], BlindSpotMaterializationConfig::default())
            .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_invalid_metric(root: &Path) -> serde_json::Value {
    let (vault, domain) = prepared_unit_vault(root);
    let before = aggregate_state(&vault);
    let error = materialize_blind_spot_alerts(
        &vault,
        &[observation(&domain, "invalid-metric", f32::NAN, 0.10)],
        BlindSpotMaterializationConfig::default(),
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_zero_max_alerts(root: &Path) -> serde_json::Value {
    let (vault, domain) = prepared_unit_vault(root);
    let before = aggregate_state(&vault);
    let error = materialize_blind_spot_alerts(
        &vault,
        &[observation(&domain, "zero-max-alerts", 0.98, 0.10)],
        BlindSpotMaterializationConfig {
            max_alerts: 0,
            ..BlindSpotMaterializationConfig::default()
        },
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_no_alerts(root: &Path) -> serde_json::Value {
    let (vault, domain) = prepared_unit_vault(root);
    let before = aggregate_state(&vault);
    let error = materialize_blind_spot_alerts(
        &vault,
        &[observation(&domain, "below-threshold", 0.55, 0.20)],
        BlindSpotMaterializationConfig::default(),
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}

fn edge_severity_filter_removes_all(root: &Path) -> serde_json::Value {
    let (vault, domain) = prepared_unit_vault(root);
    let before = aggregate_state(&vault);
    let error = materialize_blind_spot_alerts(
        &vault,
        &[observation(&domain, "medium-filtered", 0.80, 0.10)],
        BlindSpotMaterializationConfig {
            min_severity: Severity::High,
            ..BlindSpotMaterializationConfig::default()
        },
    )
    .unwrap_err();
    edge_json(before, aggregate_state(&vault), error)
}
