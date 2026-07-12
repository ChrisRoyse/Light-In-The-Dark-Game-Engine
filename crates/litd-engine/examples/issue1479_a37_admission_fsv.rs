//! Issue #1479 FSV -- DB-native A37 admission consumption for a sparse + ColBERT
//! (late-interaction) content roster.
//!
//! Acceptance alternative B of #1479: "reads a persisted DB-native/template-native
//! A37 admission for the exact roster and refuses mismatched/diagnostic cards."
//!
//! This harness proves the ENGINE MECHANISM end-to-end against real on-disk state
//! with no ONNX runtime and no canonical-vault mutation:
//!   1. a measured content roster whose active learned lenses include the sparse
//!      SPLADE family (`sparse:30522`) and the late-interaction ColBERT family
//!      (`multi:384`) -- the exact families #1479 says were being parked;
//!   2. a gate-passed A37 admission built by the REAL engine reducer, persisted to
//!      a real Aster Graph CF row, read back, and CONSUMED to persist a content
//!      assay row that is then re-read from disk with its SHA-256;
//!   3. three fail-closed edges: a mismatched-roster card refused by the consumer,
//!      a diagnostic-only card refused by the writer, and a dense-only surrogate
//!      made impossible (no admission => single-card A37 refusal, row absent).
//!
//! This is NOT a claim that the canonical panel vault's real roster passes A37
//! no-collapse; the differentiating evidence is a minimal-sufficient synthetic
//! corpus used only to exercise the real admission machinery. A live end-to-end
//! gate-pass with SPLADE/ColBERT measured from the canonical vault remains
//! blocked on provisioning those ONNX model artifacts as active panel slots.

use litd_engine::calyx_content::{
    EngineCalyxContentError, EngineContentA37AdmissionRef, EngineContentAssayReadback,
    read_engine_content_assay, store_engine_content_assay,
    store_engine_content_assay_with_a37_admission, write_engine_content_a37_admission,
};
use litd_engine::fsv_artifacts::begin_issue_run;
use serde_json::{Value, json};

#[path = "issue1479_a37_admission_fsv/admission.rs"]
mod admission;
#[path = "issue1479_a37_admission_fsv/corpus.rs"]
mod corpus;
#[path = "issue1456_engine_content_measurement_fsv/fixture.rs"]
mod fixture;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue1479_a37_admission")?;
    let vault_dir = run.run_dir().join("engine-aster-vault");
    let corpus = corpus::build_measured_corpus(&vault_dir)?;

    let positive = run_positive(&corpus, &vault_dir)?;
    let mismatched = run_mismatched_edge(&corpus, &vault_dir)?;
    let diagnostic = run_diagnostic_write_edge(&corpus, &vault_dir)?;
    let dense_only = run_dense_only_surrogate_edge(&corpus)?;

    let report = json!({
        "schema": "litd.engine.issue1479.a37_admission_fsv.v1",
        "issue": 1479,
        "source_of_truth": {
            "report_path": run.report_path().display().to_string(),
            "latest_manifest_path": run.latest_manifest_path().display().to_string(),
            "engine_vault_dir": vault_dir.display().to_string(),
            "acceptance_alternative": "B: DB-native A37 admission read back for the exact sparse+multi roster; mismatched/diagnostic cards refused",
            "not_claimed": "This does NOT assert the canonical panel vault roster passes A37 no-collapse; SPLADE/ColBERT are not provisioned as active canonical slots.",
            "manual_gate": "Manual Synapse FSV must read this report, the persisted assay row under engine_vault_dir, and the admission Graph CF value; command success alone is not proof."
        },
        "sufficiency_argument": "The minimal sufficient corpus is MIN_ASSAY_SAMPLES labeled records measured through a preloaded 10-lens dense fixture panel plus a real sparse (sparse:30522) and multi (multi:384) slot, giving a 12-lens, 3-family roster. The admission is produced by the real multi-anchor reducer over differentiating evidence, not hand-written; it only gate-passes because every lens carries marginal signal.",
        "measured_roster": corpus_summary(&corpus),
        "positive_db_admission": positive.summary,
        "edges": {
            "mismatched_roster_card_refused": mismatched,
            "diagnostic_only_card_write_refused": diagnostic,
            "dense_only_surrogate_impossible": dense_only
        },
        "acceptance": {
            "measured_roster_includes_sparse_and_multi": positive.roster_has_sparse_multi,
            "exact_roster_admission_consumed_gate_passed": positive.consumed_gate_passed,
            "assay_row_readback_sha_matches": positive.readback_sha_matches,
            "mismatched_roster_card_refused": mismatched["refused"] == true,
            "diagnostic_only_card_write_refused": diagnostic["refused"] == true,
            "dense_only_surrogate_impossible": dense_only["refused"] == true,
        }
    });

    let readback = run.write_report(&report)?;
    for field in [
        "measured_roster_includes_sparse_and_multi",
        "exact_roster_admission_consumed_gate_passed",
        "assay_row_readback_sha_matches",
        "mismatched_roster_card_refused",
        "diagnostic_only_card_write_refused",
        "dense_only_surrogate_impossible",
    ] {
        if readback.json["acceptance"][field] != true {
            return Err(format!(
                "persisted #1479 A37 admission acceptance {field} was false: {}",
                readback.json["acceptance"]
            )
            .into());
        }
    }
    println!(
        "ISSUE1479_A37_ADMISSION_FSV report={} sha256={} assay_row_sha={} admission_sha={} vault={}",
        readback.path.display(),
        readback.sha256,
        positive.assay_row_sha256,
        positive.admission_value_sha256,
        vault_dir.display()
    );
    Ok(())
}

struct PositiveOutcome {
    summary: Value,
    roster_has_sparse_multi: bool,
    consumed_gate_passed: bool,
    readback_sha_matches: bool,
    assay_row_sha256: String,
    admission_value_sha256: String,
}

fn run_positive(
    corpus: &corpus::MeasuredCorpus,
    vault_dir: &std::path::Path,
) -> Result<PositiveOutcome, Box<dyn std::error::Error>> {
    let report = admission::build_passing_admission(&corpus.roster)?;
    let admission_ref = EngineContentA37AdmissionRef::new(
        vault_dir.join("issue1479-a37-admission-cf"),
        "issue1479-exact-sparse-multi",
    );
    let written = write_engine_content_a37_admission(&admission_ref, &report)?;

    let assay_id = "issue1479-exact-sparse-multi-roster";
    let stored = store_engine_content_assay_with_a37_admission(
        &corpus.database,
        assay_id,
        &corpus.readbacks,
        &corpus.labels,
        &admission_ref,
    )?;
    let reread = read_engine_content_assay(&corpus.database, assay_id)?;

    let (has_sparse, has_multi) = non_dense_lens_projections(&stored);
    let admission_status = stored
        .report
        .a37_admission
        .as_ref()
        .map(|a| a.report.status.clone())
        .unwrap_or_default();
    let consumed_gate_passed = stored.report.a37_gate_source == "db_native_multi_anchor_admission"
        && admission_status == "gate_passed"
        && stored.report.measured_learned_lenses == 12
        && stored.report.assayed_lens_count == 12
        && stored.report.assayed_dense_lenses == corpus::DENSE_LENS_COUNT;
    let readback_sha_matches = stored.database.sha256 == reread.database.sha256;

    let summary = json!({
        "admission_ref": {
            "cf_root": admission_ref.cf_root.display().to_string(),
            "association_key": admission_ref.association_key
        },
        "admission_value_sha256": written.value_sha256,
        "admission_row_key_sha256": written.row_key_sha256,
        "admission_status": admission_status,
        "a37_gate_source": stored.report.a37_gate_source,
        "assay_row_id": stored.database.id,
        "assay_row_key": stored.database.row_key,
        "stored_row_sha256": stored.database.sha256,
        "reread_row_sha256": reread.database.sha256,
        "measured_learned_lenses": stored.report.measured_learned_lenses,
        "assayed_dense_lenses": stored.report.assayed_dense_lenses,
        "assayed_lens_count": stored.report.assayed_lens_count,
        "sparse_lens": has_sparse,
        "multi_lens": has_multi,
        "panel_state_sha256": stored.report.measured_frozen_roster.panel_state_sha256,
        "registry_roster_sha256": stored.report.measured_frozen_roster.registry_roster_sha256
    });
    Ok(PositiveOutcome {
        summary,
        roster_has_sparse_multi: has_sparse.is_some() && has_multi.is_some(),
        consumed_gate_passed,
        readback_sha_matches,
        assay_row_sha256: stored.database.sha256.clone(),
        admission_value_sha256: written.value_sha256,
    })
}

fn run_mismatched_edge(
    corpus: &corpus::MeasuredCorpus,
    vault_dir: &std::path::Path,
) -> Result<Value, Box<dyn std::error::Error>> {
    let (_other, report) = admission::build_mismatched_admission(&corpus.roster)?;
    let admission_ref = EngineContentA37AdmissionRef::new(
        vault_dir.join("issue1479-a37-mismatch-cf"),
        "issue1479-stale-roster",
    );
    // The card is self-consistent for its own roster, so the structural WRITER
    // accepts it; the CONSUMER must reject it against the measured roster.
    write_engine_content_a37_admission(&admission_ref, &report)?;
    let assay_id = "issue1479-mismatched-roster";
    let result = store_engine_content_assay_with_a37_admission(
        &corpus.database,
        assay_id,
        &corpus.readbacks,
        &corpus.labels,
        &admission_ref,
    );
    let (refused, phase, reason) = classify_measurement_error(result);
    let row_absent = assay_row_absent(corpus, assay_id);
    Ok(json!({
        "refused": refused && row_absent && reason.contains("roster mismatch"),
        "phase": phase,
        "reason": reason,
        "row_absent_after_failure": row_absent
    }))
}

fn run_diagnostic_write_edge(
    corpus: &corpus::MeasuredCorpus,
    vault_dir: &std::path::Path,
) -> Result<Value, Box<dyn std::error::Error>> {
    let report = admission::build_diagnostic_admission(&corpus.roster)?;
    let admission_ref = EngineContentA37AdmissionRef::new(
        vault_dir.join("issue1479-a37-diagnostic-cf"),
        "issue1479-diagnostic",
    );
    match write_engine_content_a37_admission(&admission_ref, &report) {
        Err(EngineCalyxContentError::Measurement { phase, reason }) => Ok(json!({
            "refused": phase == "a37_admission" && reason.contains("A37 admission refused"),
            "phase": phase,
            "reason": reason
        })),
        Ok(_) => Ok(json!({
            "refused": false,
            "reason": "diagnostic admission was unexpectedly written"
        })),
        Err(error) => Ok(json!({
            "refused": false,
            "reason": error.to_string()
        })),
    }
}

fn run_dense_only_surrogate_edge(
    corpus: &corpus::MeasuredCorpus,
) -> Result<Value, Box<dyn std::error::Error>> {
    // No admission provided: the single-card A37 gate over the sparse+multi
    // roster is diagnostic_only, so no dense-only surrogate row can be persisted.
    let assay_id = "issue1479-dense-only-surrogate";
    let result = store_engine_content_assay(
        &corpus.database,
        assay_id,
        &corpus.readbacks,
        &corpus.labels,
    );
    let (refused, phase, reason) = classify_measurement_error(result);
    let row_absent = assay_row_absent(corpus, assay_id);
    Ok(json!({
        "refused": refused
            && row_absent
            && phase == "a37_gate"
            && reason.contains("status=diagnostic_only")
            && reason.contains("no_collapse_pass=false"),
        "phase": phase,
        "reason": reason,
        "row_absent_after_failure": row_absent
    }))
}

fn corpus_summary(corpus: &corpus::MeasuredCorpus) -> Value {
    json!({
        "sample_count": corpus.readbacks.len(),
        "measured_learned_lenses": corpus.roster.lenses.len(),
        "dense_lens_count": corpus::DENSE_LENS_COUNT,
        "sparse_slot": corpus::SPARSE_SLOT,
        "sparse_lens_name": corpus::SPARSE_LENS_NAME,
        "multi_slot": corpus::MULTI_SLOT,
        "multi_lens_name": corpus::MULTI_LENS_NAME,
        "registry_roster_sha256": corpus.roster.registry_roster_sha256,
        "panel_state_sha256": corpus.roster.panel_state_sha256
    })
}

fn non_dense_lens_projections(
    stored: &EngineContentAssayReadback,
) -> (Option<Value>, Option<Value>) {
    let find = |name: &str| {
        stored
            .report
            .assayed_lenses
            .iter()
            .find(|lens| lens.lens_name == name)
            .map(|lens| {
                json!({
                    "slot_id": lens.slot_id,
                    "source_vector_kind": lens.source_vector_kind,
                    "assay_projection": lens.assay_projection,
                    "assay_dim": lens.assay_dim,
                    "assay_vector_sha256": lens.assay_vector_sha256
                })
            })
    };
    (
        find(corpus::SPARSE_LENS_NAME),
        find(corpus::MULTI_LENS_NAME),
    )
}

fn classify_measurement_error(
    result: Result<EngineContentAssayReadback, EngineCalyxContentError>,
) -> (bool, String, String) {
    match result {
        Err(EngineCalyxContentError::Measurement { phase, reason }) => (true, phase, reason),
        Ok(_) => (
            false,
            "none".to_string(),
            "assay unexpectedly succeeded".to_string(),
        ),
        Err(error) => (false, "unexpected".to_string(), error.to_string()),
    }
}

fn assay_row_absent(corpus: &corpus::MeasuredCorpus, assay_id: &str) -> bool {
    matches!(
        read_engine_content_assay(&corpus.database, assay_id),
        Err(EngineCalyxContentError::Persistence(_))
    )
}
