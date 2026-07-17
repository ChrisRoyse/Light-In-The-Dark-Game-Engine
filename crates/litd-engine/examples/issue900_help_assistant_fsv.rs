//! FSV (#900): the ONE help path returns GROUNDED, CITED content from the real
//! help corpus for a real question -- "How do I add a unit ability?".
//!
//! The help index is built from the real authored corpus (`help_corpus()`) via
//! the real content pipeline (`put_content` -> measure -> lower -> Aster), then
//! persisted into the Aster vault. A BRAND-NEW database handle reopens the vault
//! and reads the semantic index back (durable source of truth, #800) before any
//! query runs. Then the context-aware question is answered and every citation is
//! checked against the real corpus. Three edges prove the boundaries: durable
//! persistence, a loud refusal on an ungrounded question, and the loud
//! "substrate unavailable" state (#1866). Every acceptance flag gates the exit.

use std::error::Error;

use litd_engine::{
    calyx_content::{EngineCalyxContentStore, EngineContentMeasurementConfig},
    calyx_help::{
        ENGINE_CALYX_HELP_DEFAULT_LIMIT, ENGINE_CALYX_HELP_INDEX_ID,
        ENGINE_CALYX_HELP_MIN_GROUNDING_HITS, ENGINE_CALYX_HELP_SUBSTRATE_UNAVAILABLE_CODE,
        ENGINE_CALYX_HELP_UNGROUNDED_CODE, EngineHelpError, HELP_GUIDE_ADD_UNIT_ABILITY,
        HELP_GUIDE_SOURCE_PREFIX, HelpAnswer, HelpContext, answer_help_question, build_help_index,
        help_corpus,
    },
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
    calyx_semantic::read_engine_calyx_semantic_index,
    fsv_artifacts::begin_issue_run,
};
use serde_json::{Value, json};

#[path = "issue900_help_assistant_fsv/fixture.rs"]
mod fixture;

const PANEL_LENSES: usize = 12;

fn main() -> Result<(), Box<dyn Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue900_help_assistant")?;
    let vault_dir = run.run_dir().join("help-aster-vault");
    let database = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir))?;

    // Build the help index from the REAL corpus through the real content pipeline.
    let store = EngineCalyxContentStore::with_measurement_config(
        database.clone(),
        EngineContentMeasurementConfig::from_preloaded_state(
            "issue900-help-present",
            fixture::help_panel_state(PANEL_LENSES),
        ),
    );
    let corpus = help_corpus();
    let built = build_help_index(&store, &database, &corpus, ENGINE_CALYX_HELP_INDEX_ID)?;

    // Durable source of truth (#800): a fresh handle reopens the vault and reads
    // the persisted semantic index back BEFORE any query touches it.
    let reopened = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir))?;
    let stored = read_engine_calyx_semantic_index(&reopened, ENGINE_CALYX_HELP_INDEX_ID)?;
    let durable_index = stored.index.index_fingerprint == built.index.index_fingerprint
        && !stored.database.sha256.is_empty()
        && stored.index.records.len() == corpus.len();

    // The real question, answered with editor context (active panel + selection).
    let context = HelpContext::new(
        "How do I add a unit ability?",
        "Object Editor",
        Some("base.unit.footman".to_string()),
    );
    let answer = answer_help_question(
        &stored.index,
        &context,
        ENGINE_CALYX_HELP_DEFAULT_LIMIT,
        ENGINE_CALYX_HELP_MIN_GROUNDING_HITS,
    )?;
    let grounded = grounded_summary(&answer);

    // Edge 1: an ungrounded question refuses LOUD, never a stub.
    let refusal = answer_help_question(
        &stored.index,
        &HelpContext::new("xyzzy qqqzzz zzznomatch", "", None),
        ENGINE_CALYX_HELP_DEFAULT_LIMIT,
        ENGINE_CALYX_HELP_MIN_GROUNDING_HITS,
    )?;
    let refusal_ok = refusal.refused
        && !refusal.grounded
        && refusal.refusal_code.as_deref() == Some(ENGINE_CALYX_HELP_UNGROUNDED_CODE)
        && refusal.citations.is_empty();

    // Edge 2: substrate unavailable fails LOUD (#1866), not a stub answer.
    let missing_panel = run.run_dir().join("missing-panel-vault-does-not-exist");
    let unavailable = unavailable_edge(&database, missing_panel)?;

    let acceptance = json!({
        "grounded": answer.grounded,
        "not_refused": !answer.refused,
        "primary_is_add_unit_ability_guide": grounded["primary_is_add_unit_ability_guide"],
        "cites_add_unit_ability_guide": grounded["cites_add_unit_ability_guide"],
        "cited_guide_has_source_and_hash": grounded["cited_guide_has_source_and_hash"],
        "cites_project_ability_entity": grounded["cites_project_ability_entity"],
        "matched_ability_and_unit": grounded["matched_ability_and_unit"],
        "context_folded_into_query": grounded["context_folded_into_query"],
        "answer_fingerprinted": grounded["answer_fingerprinted"],
        "durable_persisted_index": durable_index,
        "refusal_is_loud": refusal_ok,
        "unavailable_is_loud": unavailable["passed"],
    });

    let report = json!({
        "schema": "litd.engine.issue900.help_assistant_fsv.v1",
        "issue": 900,
        "source_of_truth": {
            "report_path": run.report_path().display().to_string(),
            "latest_manifest_path": run.latest_manifest_path().display().to_string(),
            "help_vault_dir": vault_dir.display().to_string(),
            "environment": {
                "ORT_DYLIB_PATH_present": std::env::var_os("ORT_DYLIB_PATH").is_some()
            },
            "manual_gate": "Manual FSV must read this report, the latest manifest, and the Aster rows under help_vault_dir; command success alone is not proof."
        },
        "sufficiency_argument": "One real question against the whole authored help corpus is the smallest input that proves the ONE help path end to end: build the index through the real content pipeline, persist it into Aster, reopen with a fresh handle and read it back, then answer a context-aware 'How do I add a unit ability?' and verify the grounded answer CITES the real add-unit-ability guide (with real source path + input sha256) AND the concrete project ability entity. A refusal edge and an unavailable edge prove the assistant fails loud rather than stubbing.",
        "corpus_size": corpus.len(),
        "grounded_answer": grounded,
        "answer": answer,
        "refusal_edge": refusal,
        "unavailable_edge": unavailable,
        "durable_index": {
            "built_fingerprint": built.index.index_fingerprint,
            "stored_fingerprint": stored.index.index_fingerprint,
            "stored_database_sha256": stored.database.sha256,
            "stored_record_count": stored.index.records.len(),
        },
        "acceptance": acceptance
    });

    let readback = run.write_report(&report)?;
    for (field, value) in readback.json["acceptance"]
        .as_object()
        .expect("acceptance object")
    {
        if value != true {
            return Err(format!(
                "persisted issue900 acceptance {field} was not true: {}",
                readback.json["acceptance"]
            )
            .into());
        }
    }
    println!(
        "ISSUE900_HELP_ASSISTANT_FSV report={} sha256={} grounded={} primary={} citations={} refused_edge={} unavailable_edge={} index_fingerprint={}",
        readback.path.display(),
        readback.sha256,
        answer.grounded,
        answer.primary_source_path,
        answer.citation_count,
        refusal.refused,
        unavailable["passed"],
        stored.index.index_fingerprint
    );
    Ok(())
}

fn grounded_summary(answer: &HelpAnswer) -> Value {
    let add_unit_ability_source =
        format!("{HELP_GUIDE_SOURCE_PREFIX}{HELP_GUIDE_ADD_UNIT_ABILITY}");
    let cited_guide = answer
        .citations
        .iter()
        .find(|citation| citation.content_id == HELP_GUIDE_ADD_UNIT_ABILITY);
    let cited_guide_has_source_and_hash = cited_guide
        .map(|citation| {
            citation.is_guide
                && citation.source_path == add_unit_ability_source
                && !citation.input_sha256.trim().is_empty()
        })
        .unwrap_or(false);
    let matched_ability_and_unit = cited_guide
        .map(|citation| {
            citation.matched_terms.iter().any(|term| term == "ability")
                && citation.matched_terms.iter().any(|term| term == "unit")
        })
        .unwrap_or(false);
    json!({
        "question": answer.question,
        "augmented_query": answer.augmented_query,
        "summary": answer.summary,
        "primary_title": answer.primary_title,
        "primary_source_path": answer.primary_source_path,
        "citation_count": answer.citation_count,
        "citations": answer.citations,
        "primary_is_add_unit_ability_guide": answer.primary_source_path == add_unit_ability_source,
        "cites_add_unit_ability_guide": cited_guide.is_some(),
        "cited_guide_has_source_and_hash": cited_guide_has_source_and_hash,
        "cites_project_ability_entity": answer
            .citations
            .iter()
            .any(|citation| citation.content_id == "ability.issue732.defend"),
        "matched_ability_and_unit": matched_ability_and_unit,
        "context_folded_into_query": answer.augmented_query.contains("base.unit.footman")
            && answer.augmented_query.contains("Object Editor"),
        "answer_fingerprinted": answer.answer_fingerprint.len() >= 32,
    })
}

fn unavailable_edge(
    database: &EngineCalyxDatabase,
    missing_panel: std::path::PathBuf,
) -> Result<Value, Box<dyn Error>> {
    // A content store whose measurement panel vault does not exist: the help
    // index build must fail LOUD with the substrate-unavailable code (#1866).
    let store = EngineCalyxContentStore::with_measurement_config(
        database.clone(),
        EngineContentMeasurementConfig::from_panel_vault(missing_panel),
    );
    match build_help_index(
        &store,
        database,
        &help_corpus(),
        "issue900-help-unavailable",
    ) {
        Err(EngineHelpError::Unavailable { code, reason }) => Ok(json!({
            "code": code,
            "reason": reason,
            "passed": code == ENGINE_CALYX_HELP_SUBSTRATE_UNAVAILABLE_CODE && !reason.trim().is_empty(),
        })),
        Err(other) => Ok(json!({ "passed": false, "unexpected_error": other.to_string() })),
        Ok(_) => Ok(json!({ "passed": false, "unexpected": "help index built without substrate" })),
    }
}
