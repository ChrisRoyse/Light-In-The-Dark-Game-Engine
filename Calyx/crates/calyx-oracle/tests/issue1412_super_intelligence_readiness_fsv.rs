use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_oracle::{
    CALYX_ORACLE_READINESS_INVALID_INPUT, DomainId, ShortCircuit,
    materialize_super_intelligence_readiness, read_super_intelligence_readiness_at,
};
use serde_json::{Value, json};

mod issue1412_super_intelligence_readiness_support;
use issue1412_super_intelligence_readiness_support as support;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const ISSUE: u64 = 1_412;

#[test]
fn issue1412_super_intelligence_readiness_fsv() {
    let root = fsv_root();
    fs::create_dir_all(&root).unwrap();

    let happy = happy_path(&root.join("happy"));
    let blocked = blocked_domain_materializes_gate(&root.join("blocked-domain"));
    let empty = empty_domains_preserves_state(&root.join("empty-domains"));
    let duplicate = duplicate_domain_preserves_state(&root.join("duplicate-domain"));
    let source_error = source_error_preserves_state(&root.join("source-error"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Six-tier super-intelligence readiness is persisted in Aster Graph CF with Ledger provenance; decoded Graph bytes and Ledger rows are read back from the durable vault",
        "synapse_manual_verification": "No Synapse/computer-control tools are exposed in this session; Calyx-only state was verified by direct durable Aster Graph CF and Ledger CF byte readback",
        "happy": happy,
        "blocked_domain": blocked,
        "edges": {
            "empty_domains_preserves_state": empty,
            "duplicate_domain_preserves_state": duplicate,
            "source_error_preserves_state": source_error,
        },
    });
    let readback_path = root.join("issue1412-super-intelligence-readiness-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();
    write_blake3_manifest(&root, std::slice::from_ref(&readback_path));

    println!("ISSUE1412_FSV_ROOT={}", root.display());
    println!("ISSUE1412_READBACK={}", readback_path.display());
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "issue": ISSUE,
            "readback": readback_path.display().to_string(),
            "happy": {
                "domain_count": readback["happy"]["run"]["row"]["domain_count"].clone(),
                "ready_domain_count": readback["happy"]["run"]["row"]["ready_domain_count"].clone(),
                "overall_ready": readback["happy"]["run"]["row"]["overall_ready"].clone(),
            },
            "blocked_domain": {
                "blocked_domain_count": readback["blocked_domain"]["run"]["row"]["blocked_domain_count"].clone(),
                "failing_tier": readback["blocked_domain"]["run"]["row"]["domains"][2]["failing_tier"].clone(),
            },
            "edges": {
                "empty_domains": readback["edges"]["empty_domains_preserves_state"]["error_code"].clone(),
                "duplicate_domain": readback["edges"]["duplicate_domain_preserves_state"]["error_code"].clone(),
                "source_error": readback["edges"]["source_error_preserves_state"]["error_code"].clone(),
            },
        }))
        .unwrap()
    );

    assert_eq!(readback["happy"]["before"]["readiness_rows"], 0);
    assert_eq!(readback["happy"]["before"]["ledger_rows"], 0);
    assert_eq!(readback["happy"]["after"]["readiness_rows"], 1);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 1);
    assert_eq!(readback["happy"]["run"]["row"]["domain_count"], 3);
    assert_eq!(readback["happy"]["run"]["row"]["ready_domain_count"], 3);
    assert_eq!(readback["happy"]["run"]["row"]["blocked_domain_count"], 0);
    assert_eq!(readback["happy"]["run"]["row"]["overall_ready"], true);
    assert_eq!(
        readback["happy"]["loaded_row"],
        readback["happy"]["run"]["row"]
    );
    assert_eq!(
        readback["happy"]["readiness_rows"][0]["decoded"],
        readback["happy"]["run"]["row"]
    );
    assert_all_domains_have_six_tiers(&readback["happy"]["run"]["row"]);
    assert_eq!(readback["happy"]["ledger_rows"][0]["kind"], "assay");
    assert_eq!(
        readback["happy"]["ledger_rows"][0]["payload"]["mode"],
        "super_intelligence_readiness"
    );
    assert_eq!(
        readback["happy"]["ledger_rows"][0]["payload"]["overall_ready"],
        true
    );
    assert_eq!(readback["happy"]["ledger_rows"][0]["hash_verified"], true);
    assert_eq!(
        readback["happy"]["run"]["row"]["lowered_artifact"]["kind"],
        "super_intelligence_readiness_gate"
    );

    assert_eq!(
        readback["blocked_domain"]["run"]["row"]["overall_ready"],
        false
    );
    assert_eq!(
        readback["blocked_domain"]["run"]["row"]["blocked_domain_count"],
        1
    );
    assert_eq!(
        readback["blocked_domain"]["run"]["row"]["domains"][2]["domain"],
        "game-ability"
    );
    assert_eq!(
        readback["blocked_domain"]["run"]["row"]["domains"][2]["failing_tier"],
        "panel_sufficient"
    );

    support::assert_edge_preserved(
        &readback["edges"]["empty_domains_preserves_state"],
        CALYX_ORACLE_READINESS_INVALID_INPUT,
    );
    support::assert_edge_preserved(
        &readback["edges"]["duplicate_domain_preserves_state"],
        CALYX_ORACLE_READINESS_INVALID_INPUT,
    );
    support::assert_edge_preserved(
        &readback["edges"]["source_error_preserves_state"],
        "CALYX_SYNTHETIC_CALIBRATION_DOWN",
    );
}

fn happy_path(root: &Path) -> Value {
    let fixture = support::Fixture::all_pass(root);
    let domains = support::domains();
    let requests = fixture.requests(&domains);
    let before = support::aggregate_state(&fixture.vault);
    let run = materialize_super_intelligence_readiness(
        &fixture.vault,
        support::GATE_ID,
        &requests,
        &fixture.clock,
        ShortCircuit::MeasureAll,
    )
    .expect("readiness run");
    let after = support::aggregate_state(&fixture.vault);
    let loaded = read_super_intelligence_readiness_at(&fixture.vault, run.write_seq, &run.key)
        .unwrap()
        .expect("readiness row");
    assert_eq!(loaded, run.row);
    json!({
        "before": before,
        "after": after,
        "run": run,
        "loaded_row": loaded,
        "readiness_rows": support::raw_readiness_rows(&fixture.vault),
        "ledger_rows": support::raw_ledger_rows(&fixture.vault),
    })
}

fn blocked_domain_materializes_gate(root: &Path) -> Value {
    let fixture = support::Fixture::ability_panel_blocked(root);
    let domains = support::domains();
    let requests = fixture.requests(&domains);
    let before = support::aggregate_state(&fixture.vault);
    let run = materialize_super_intelligence_readiness(
        &fixture.vault,
        support::GATE_ID,
        &requests,
        &fixture.clock,
        ShortCircuit::MeasureAll,
    )
    .expect("blocked readiness run");
    let after = support::aggregate_state(&fixture.vault);
    json!({
        "before": before,
        "after": after,
        "run": run,
        "readiness_rows": support::raw_readiness_rows(&fixture.vault),
        "ledger_rows": support::raw_ledger_rows(&fixture.vault),
    })
}

fn empty_domains_preserves_state(root: &Path) -> Value {
    let fixture = support::Fixture::all_pass(root);
    let before = support::aggregate_state(&fixture.vault);
    let requests = fixture.requests(&[]);
    let error = materialize_super_intelligence_readiness(
        &fixture.vault,
        support::GATE_ID,
        &requests,
        &fixture.clock,
        ShortCircuit::MeasureAll,
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&fixture.vault), error)
}

fn duplicate_domain_preserves_state(root: &Path) -> Value {
    let fixture = support::Fixture::all_pass(root);
    let before = support::aggregate_state(&fixture.vault);
    let requests = fixture.requests(&[DomainId::from("game-unit"), DomainId::from("game-unit")]);
    let error = materialize_super_intelligence_readiness(
        &fixture.vault,
        support::GATE_ID,
        &requests,
        &fixture.clock,
        ShortCircuit::MeasureAll,
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&fixture.vault), error)
}

fn source_error_preserves_state(root: &Path) -> Value {
    let fixture = support::Fixture::calibration_error(root);
    let domains = support::domains();
    let requests = fixture.requests(&domains);
    let before = support::aggregate_state(&fixture.vault);
    let error = materialize_super_intelligence_readiness(
        &fixture.vault,
        support::GATE_ID,
        &requests,
        &fixture.clock,
        ShortCircuit::MeasureAll,
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&fixture.vault), error)
}

fn assert_all_domains_have_six_tiers(row: &Value) {
    for domain in row["domains"].as_array().unwrap() {
        assert_eq!(domain["tier_count"], 6);
        assert_eq!(domain["passed_tiers"], 6);
        assert_eq!(domain["failed_tiers"], 0);
        assert_eq!(domain["overall_ready"], true);
        assert_eq!(domain["report"]["tiers"].as_array().unwrap().len(), 6);
    }
}

fn write_blake3_manifest(root: &Path, paths: &[PathBuf]) {
    let mut manifest = String::new();
    for path in paths {
        let bytes = fs::read(path).expect("read artifact");
        let name = path.file_name().unwrap().to_string_lossy();
        manifest.push_str(&format!("{}  {name}\n", blake3::hash(&bytes).to_hex()));
    }
    fs::write(root.join("BLAKE3SUMS.txt"), manifest).expect("write blake3 manifest");
}

fn fsv_root() -> PathBuf {
    let base = std::env::var_os("CALYX_FSV_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target").join("fsv"));
    base.join("issue1412_super_intelligence_readiness")
        .join(format!(
            "{}-{}",
            process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ))
}
