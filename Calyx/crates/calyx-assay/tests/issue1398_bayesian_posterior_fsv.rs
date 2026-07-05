use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_assay::{
    AssayStore, AssaySubject, CALYX_BAYESIAN_POSTERIOR_INVALID_CONFIG, EstimatorKind,
    materialize_structured_bayesian_posterior,
};
use serde_json::json;

mod issue1398_bayesian_posterior_support;
use issue1398_bayesian_posterior_support as support;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const ISSUE: u64 = 1_398;

#[test]
fn issue1398_structured_bayesian_posterior_fsv() {
    let root = fsv_root();
    fs::create_dir_all(&root).unwrap();

    let happy = happy_path(&root.join("happy"));
    let empty_domain = edge_empty_domain_preserves_state(&root.join("edge-empty-domain"));
    let duplicate_source = edge_duplicate_source_preserves_state(&root.join("edge-duplicate"));
    let missing_scalar = edge_missing_scalar_preserves_state(&root.join("edge-missing-scalar"));
    let zero_exposure = edge_zero_exposure_preserves_state(&root.join("edge-zero-exposure"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Aster Base CF structured scalar rows feed Gamma-Poisson and Beta-Bernoulli posterior materialization; Aster Assay CF BayesianPosterior rows and Ledger CF rows are reloaded and decoded after commit",
        "happy": happy,
        "edges": {
            "empty_domain_preserves_state": empty_domain,
            "duplicate_source_preserves_state": duplicate_source,
            "missing_scalar_preserves_state": missing_scalar,
            "zero_exposure_preserves_state": zero_exposure,
        },
    });
    let readback_path = root.join("issue1398-bayesian-posterior-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();

    println!("ISSUE1398_FSV_ROOT={}", root.display());
    println!("ISSUE1398_READBACK={}", readback_path.display());
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "issue": ISSUE,
            "readback": readback_path.display().to_string(),
            "happy": {
                "before": readback["happy"]["before"].clone(),
                "after": readback["happy"]["after"].clone(),
                "persisted_rows": readback["happy"]["run"]["persisted_rows"].clone(),
                "gamma_poisson": readback["happy"]["run"]["report"]["gamma_poisson"].clone(),
                "beta_bernoulli": readback["happy"]["run"]["report"]["beta_bernoulli"].clone(),
                "mean_rate": readback["happy"]["run"]["report"]["mean_rate"].clone(),
                "mean_consistency": readback["happy"]["run"]["report"]["mean_consistency"].clone(),
                "reliable": readback["happy"]["run"]["report"]["reliable"].clone(),
            },
            "edges": {
                "empty_domain": readback["edges"]["empty_domain_preserves_state"]["error_code"].clone(),
                "duplicate_source": readback["edges"]["duplicate_source_preserves_state"]["error_code"].clone(),
                "missing_scalar": readback["edges"]["missing_scalar_preserves_state"]["error_code"].clone(),
                "zero_exposure": readback["edges"]["zero_exposure_preserves_state"]["error_code"].clone(),
            },
        }))
        .unwrap()
    );

    assert_eq!(readback["happy"]["after"]["assay_rows"], 1);
    assert_eq!(
        readback["happy"]["after"]["ledger_rows"],
        readback["happy"]["before"]["ledger_rows"].as_u64().unwrap() + 1
    );
    assert_eq!(readback["happy"]["run"]["persisted_rows"], 1);
    let report = &readback["happy"]["run"]["report"];
    assert_eq!(report["observations"]["event_count"], 3);
    assert_eq!(report["observations"]["exposure_interval"], 4.0);
    assert_eq!(report["observations"]["consistency_successes"], 7);
    assert_eq!(report["observations"]["consistency_failures"], 1);
    assert_eq!(report["gamma_poisson"]["alpha"], 4.0);
    assert_eq!(report["gamma_poisson"]["beta"], 5.0);
    assert_eq!(report["beta_bernoulli"]["alpha"], 8.0);
    assert_eq!(report["beta_bernoulli"]["beta"], 2.0);
    assert!((report["mean_rate"].as_f64().unwrap() - 0.8).abs() <= f64::EPSILON);
    assert!((report["mean_consistency"].as_f64().unwrap() - 0.8).abs() <= f64::EPSILON);
    assert_eq!(report["reliable"], true);
    assert_eq!(
        readback["happy"]["assay_rows"][0]["decoded"]["estimate"]["estimator"],
        "bayesian_posterior"
    );

    assert_edge_preserved(
        &readback["edges"]["empty_domain_preserves_state"],
        CALYX_BAYESIAN_POSTERIOR_INVALID_CONFIG,
    );
    assert_edge_preserved(
        &readback["edges"]["duplicate_source_preserves_state"],
        CALYX_BAYESIAN_POSTERIOR_INVALID_CONFIG,
    );
    assert_edge_preserved(
        &readback["edges"]["missing_scalar_preserves_state"],
        CALYX_BAYESIAN_POSTERIOR_INVALID_CONFIG,
    );
    assert_edge_preserved(
        &readback["edges"]["zero_exposure_preserves_state"],
        CALYX_BAYESIAN_POSTERIOR_INVALID_CONFIG,
    );
}

fn happy_path(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let before = support::aggregate_state(&vault);
    let run =
        materialize_structured_bayesian_posterior(&vault, support::domain(), support::config())
            .expect("materialize bayesian posterior");
    let after = support::aggregate_state(&vault);
    let loaded = AssayStore::load_from_vault(&vault).unwrap();
    let subject = AssaySubject::BayesianPosterior {
        domain_id: support::domain().id,
    };
    assert_eq!(
        loaded
            .get(&run.cache_key, &subject)
            .unwrap()
            .estimate
            .estimator,
        EstimatorKind::BayesianPosterior
    );
    json!({
        "before": before,
        "after": after,
        "run": run.clone(),
        "assay_rows": support::raw_assay_rows(&vault, run.write_seq, &loaded),
        "ledger_rows": support::raw_ledger_rows(&vault, run.write_seq),
        "source_proof": support::source_proof(&vault, &[support::GOOD_A, support::GOOD_B, support::GOOD_C]),
    })
}

fn edge_empty_domain_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let before = support::aggregate_state(&vault);
    let error = materialize_structured_bayesian_posterior(
        &vault,
        support::empty_domain(),
        support::config(),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_duplicate_source_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::prepared_vault(root);
    let before = support::aggregate_state(&vault);
    let mut domain = support::domain();
    domain.cx_ids.push(domain.cx_ids[0]);
    let error =
        materialize_structured_bayesian_posterior(&vault, domain, support::config()).unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_missing_scalar_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::missing_scalar_vault(root);
    let before = support::aggregate_state(&vault);
    let error = materialize_structured_bayesian_posterior(
        &vault,
        support::single_domain(support::MISSING),
        support::config(),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn edge_zero_exposure_preserves_state(root: &Path) -> serde_json::Value {
    let vault = support::zero_exposure_vault(root);
    let before = support::aggregate_state(&vault);
    let error = materialize_structured_bayesian_posterior(
        &vault,
        support::single_domain(support::ZERO_EXPOSURE),
        support::config(),
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&vault), error)
}

fn assert_edge_preserved(edge: &serde_json::Value, code: &str) {
    support::assert_edge_preserved(edge, code);
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1398_bayesian_posterior").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}
