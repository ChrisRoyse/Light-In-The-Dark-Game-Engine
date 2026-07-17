//! Grounded-help engine tests (#900): grounded+cited happy path, context
//! steering, loud refusal when ungrounded, invalid input, and the fail-loud
//! "substrate unavailable" state (#1866).

use crate::{
    calyx_content::{
        EngineCalyxContentStore, EngineContentMeasurementConfig, EngineContentRecord,
        EngineContentSource,
    },
    calyx_content_tests::default_fixture_content_store,
    calyx_help::{
        ENGINE_CALYX_HELP_DEFAULT_LIMIT, ENGINE_CALYX_HELP_MIN_GROUNDING_HITS,
        ENGINE_CALYX_HELP_SUBSTRATE_UNAVAILABLE_CODE, ENGINE_CALYX_HELP_UNGROUNDED_CODE,
        EngineHelpError, HELP_GUIDE_ADD_UNIT_ABILITY, HelpContext, answer_help_question,
        build_help_index, help_corpus,
    },
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
    calyx_semantic::EngineCalyxSemanticIndex,
    test_temp::TestTempDir,
};

fn grounded_help_index(label: &str) -> (EngineCalyxSemanticIndex, TestTempDir) {
    let vault_dir = TestTempDir::new(&format!("issue900-help-{label}"));
    let database =
        EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir)).unwrap();
    let store = default_fixture_content_store(database.clone(), label);
    let readback = build_help_index(&store, &database, &help_corpus(), "issue900-help-index")
        .expect("help index builds over the fixture substrate");
    (readback.index, vault_dir)
}

#[test]
fn help_add_unit_ability_is_grounded_and_cited() {
    let (index, _vault) = grounded_help_index("add-ability");
    let context = HelpContext::new(
        "How do I add a unit ability?",
        "Object Editor",
        Some("base.unit.footman".to_string()),
    );
    let answer = answer_help_question(
        &index,
        &context,
        ENGINE_CALYX_HELP_DEFAULT_LIMIT,
        ENGINE_CALYX_HELP_MIN_GROUNDING_HITS,
    )
    .unwrap();

    assert!(answer.grounded, "answer must be grounded: {answer:?}");
    assert!(!answer.refused);
    assert!(answer.refusal_code.is_none());
    assert_eq!(
        answer.primary_source_path,
        format!("help://editor/guides/{HELP_GUIDE_ADD_UNIT_ABILITY}")
    );
    assert!(answer.citation_count >= 1);
    let cited = answer
        .citations
        .iter()
        .find(|citation| citation.content_id == HELP_GUIDE_ADD_UNIT_ABILITY)
        .expect("the add-unit-ability guide is cited");
    assert!(cited.is_guide);
    assert_eq!(cited.kind, "guide");
    assert!(!cited.input_sha256.trim().is_empty());
    assert!(cited.source_path.starts_with("help://editor/guides/"));
    assert!(cited.matched_terms.iter().any(|term| term == "ability"));
    assert!(cited.matched_terms.iter().any(|term| term == "unit"));
    // The concrete project ability the sample footman owns should also ground.
    assert!(
        answer
            .citations
            .iter()
            .any(|citation| citation.content_id == "ability.issue732.defend"),
        "the live-project ability is cited too: {:?}",
        answer.citations
    );
    assert!(answer.answer_fingerprint.len() >= 32);
    assert!(answer.augmented_query.contains("base.unit.footman"));
    assert!(answer.augmented_query.contains("Object Editor"));
}

#[test]
fn help_context_steers_retrieval() {
    let (index, _vault) = grounded_help_index("context");
    // The same vague question, different active panel -> different grounded guide.
    let terrain = answer_help_question(
        &index,
        &HelpContext::new("How do I do this here", "Terrain brush", None),
        ENGINE_CALYX_HELP_DEFAULT_LIMIT,
        ENGINE_CALYX_HELP_MIN_GROUNDING_HITS,
    )
    .unwrap();
    let triggers = answer_help_question(
        &index,
        &HelpContext::new("How do I do this here", "Trigger event editor", None),
        ENGINE_CALYX_HELP_DEFAULT_LIMIT,
        ENGINE_CALYX_HELP_MIN_GROUNDING_HITS,
    )
    .unwrap();

    assert!(terrain.grounded && triggers.grounded);
    assert_ne!(terrain.augmented_query, triggers.augmented_query);
    assert_eq!(terrain.citations[0].content_id, "guide-paint-terrain");
    assert_eq!(triggers.citations[0].content_id, "guide-create-trigger");
}

#[test]
fn help_refuses_loud_when_ungrounded() {
    let (index, _vault) = grounded_help_index("refuse");
    let answer = answer_help_question(
        &index,
        &HelpContext::new("xyzzy qqqzzz zzznomatch", "", None),
        ENGINE_CALYX_HELP_DEFAULT_LIMIT,
        ENGINE_CALYX_HELP_MIN_GROUNDING_HITS,
    )
    .unwrap();

    assert!(!answer.grounded);
    assert!(answer.refused);
    assert_eq!(
        answer.refusal_code.as_deref(),
        Some(ENGINE_CALYX_HELP_UNGROUNDED_CODE)
    );
    assert!(answer.citations.is_empty());
    assert_eq!(answer.citation_count, 0);
    assert!(answer.primary_source_path.is_empty());
}

#[test]
fn help_rejects_empty_question() {
    let (index, _vault) = grounded_help_index("empty-q");
    match answer_help_question(
        &index,
        &HelpContext::new("   ", "Object Editor", None),
        ENGINE_CALYX_HELP_DEFAULT_LIMIT,
        ENGINE_CALYX_HELP_MIN_GROUNDING_HITS,
    ) {
        Err(EngineHelpError::InvalidInput { field, .. }) => assert_eq!(field, "question"),
        other => panic!("expected empty-question rejection, got {other:?}"),
    }
}

#[test]
fn help_build_rejects_empty_corpus() {
    let vault_dir = TestTempDir::new("issue900-help-empty-corpus");
    let database =
        EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir)).unwrap();
    let store = default_fixture_content_store(database.clone(), "empty-corpus");
    match build_help_index(&store, &database, &[], "issue900-empty") {
        Err(EngineHelpError::InvalidInput { field, .. }) => assert_eq!(field, "corpus"),
        other => panic!("expected empty-corpus rejection, got {other:?}"),
    }
}

#[test]
fn help_fails_loud_when_substrate_unavailable() {
    // Point the content store at a measurement panel vault that does not exist:
    // put_content must fail LOUD, and the help engine surfaces it as an
    // Unavailable state naming the missing source of truth (#1866), never a stub.
    let vault_dir = TestTempDir::new("issue900-help-unavailable");
    let database =
        EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir)).unwrap();
    let missing_panel = vault_dir.path().join("does-not-exist-panel-vault");
    let store = EngineCalyxContentStore::with_measurement_config(
        database.clone(),
        EngineContentMeasurementConfig::from_panel_vault(missing_panel),
    );
    match build_help_index(&store, &database, &tiny_corpus(), "issue900-unavailable") {
        Err(EngineHelpError::Unavailable { code, reason }) => {
            assert_eq!(code, ENGINE_CALYX_HELP_SUBSTRATE_UNAVAILABLE_CODE);
            assert!(!reason.trim().is_empty(), "reason names the failure");
        }
        other => panic!("expected loud unavailable state, got {other:?}"),
    }
}

fn tiny_corpus() -> Vec<EngineContentRecord> {
    vec![EngineContentRecord {
        kind: crate::calyx_content::EngineContentKind::Lore,
        id: "guide-probe".to_string(),
        display_name: "Probe".to_string(),
        payload: serde_json::json!({"doc_kind": "guide", "summary": "probe"}),
        source: EngineContentSource {
            path: "help://editor/guides/guide-probe".to_string(),
            author: "issue900-test".to_string(),
            source_hash: litd_hash::sha256_hex(b"issue900:probe"),
        },
        anchors: Vec::new(),
    }]
}
