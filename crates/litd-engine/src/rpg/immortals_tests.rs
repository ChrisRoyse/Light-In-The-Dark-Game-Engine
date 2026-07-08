use crate::{
    EngineError,
    math::FixedVec3,
    rpg::{
        ImmortalActionKind, ImmortalDefinition, ImmortalEvaluationInput, ImmortalRules,
        ImmortalSignal, ImmortalSignalKind, RPG_IMMORTAL_SCHEMA, evaluate_immortal_signal,
    },
    rpg_themes_test_fixture::{happy_catalog, happy_input, happy_rules, mismatch_input},
    sim_order::SimOrderSourceKind,
};

#[test]
fn issue965_accepts_all_immortal_action_kinds() {
    let decisions = [
        eval(signal(
            "signal.prayer",
            ImmortalSignalKind::Prayer,
            ImmortalActionKind::GrantEmpowerment,
        )),
        eval(signal(
            "signal.quest",
            ImmortalSignalKind::QuestOpportunity,
            ImmortalActionKind::IssueQuest,
        )),
        eval(signal(
            "signal.event",
            ImmortalSignalKind::EventOpportunity,
            ImmortalActionKind::RunEvent,
        )),
        eval(signal(
            "signal.rule_break",
            ImmortalSignalKind::RuleBreak,
            ImmortalActionKind::EnforceRoleplay,
        )),
        eval(signal(
            "signal.possess",
            ImmortalSignalKind::PossessionRequest,
            ImmortalActionKind::PossessMob,
        )),
    ]
    .map(Result::unwrap);

    assert!(decisions.iter().all(|decision| decision.accepted));
    assert_eq!(decisions[0].lowered_effects[0].empowerment_tier, Some(51));
    assert!(decisions[1].lowered_effects[0].quest_id.is_some());
    assert!(decisions[2].lowered_effects[0].event_id.is_some());
    assert_eq!(
        decisions[3].lowered_effects[0]
            .enforcement_severity
            .as_deref(),
        Some("warning")
    );
    let order = decisions[4].lowered_effects[0].sim_order.unwrap();
    assert_eq!(order.source.kind, SimOrderSourceKind::LoweredAgent);
    assert_eq!(order.source.id, 965);
}

#[test]
fn issue965_refuses_empowerment_without_theme_fit() {
    let mut input = base_input(signal(
        "signal.mismatch",
        ImmortalSignalKind::Prayer,
        ImmortalActionKind::GrantEmpowerment,
    ));
    input.theme_input = mismatch_input();

    let decision = evaluate_immortal_signal(&input, &ImmortalRules::mud_defaults()).unwrap();
    assert!(!decision.accepted);
    assert_eq!(decision.grade, "religion_mismatch");
    assert_eq!(decision.effect_count, 0);
}

#[test]
fn issue965_fails_closed_on_invalid_edges() {
    let mut duplicate = base_input(signal(
        "signal.duplicate",
        ImmortalSignalKind::Prayer,
        ImmortalActionKind::GrantEmpowerment,
    ));
    duplicate
        .catalog
        .immortals
        .push(duplicate.catalog.immortals[0].clone());
    assert_code(
        evaluate_immortal_signal(&duplicate, &ImmortalRules::mud_defaults()),
        "LITD-RPG-IMMORTAL-INVALID-CONFIG",
    );

    let mut unknown = base_input(signal(
        "signal.unknown",
        ImmortalSignalKind::Prayer,
        ImmortalActionKind::GrantEmpowerment,
    ));
    unknown.signal.immortal_id = "immortal.missing".to_string();
    assert_code(
        evaluate_immortal_signal(&unknown, &ImmortalRules::mud_defaults()),
        "LITD-RPG-IMMORTAL-INVALID-CONFIG",
    );

    let mut outside_ward = base_input(signal(
        "signal.outside",
        ImmortalSignalKind::Prayer,
        ImmortalActionKind::GrantEmpowerment,
    ));
    outside_ward.signal.tags.push("forbidden".to_string());
    assert_code(
        evaluate_immortal_signal(&outside_ward, &ImmortalRules::mud_defaults()),
        "LITD-RPG-IMMORTAL-INVALID-CONFIG",
    );

    let mut missing_body = base_input(signal(
        "signal.no_body",
        ImmortalSignalKind::PossessionRequest,
        ImmortalActionKind::PossessMob,
    ));
    missing_body.signal.target_body_id = None;
    assert_code(
        evaluate_immortal_signal(&missing_body, &ImmortalRules::mud_defaults()),
        "LITD-RPG-IMMORTAL-INVALID-CONFIG",
    );
}

fn eval(signal: ImmortalSignal) -> Result<crate::rpg::ImmortalDecisionReadback, EngineError> {
    evaluate_immortal_signal(&base_input(signal), &ImmortalRules::mud_defaults())
}

fn base_input(signal: ImmortalSignal) -> ImmortalEvaluationInput {
    ImmortalEvaluationInput {
        catalog: crate::rpg::ImmortalCatalog {
            schema: RPG_IMMORTAL_SCHEMA.to_string(),
            catalog_id: "catalog.issue965.immortals".to_string(),
            immortals: vec![immortal()],
        },
        theme_catalog: happy_catalog(),
        theme_rules: happy_rules(),
        theme_input: happy_input(),
        signal,
    }
}

fn immortal() -> ImmortalDefinition {
    ImmortalDefinition {
        immortal_id: "immortal.luminara".to_string(),
        display_name: "Luminara".to_string(),
        religion_id: "religion.dawn_court".to_string(),
        allowed_actions: vec![
            ImmortalActionKind::GrantEmpowerment,
            ImmortalActionKind::IssueQuest,
            ImmortalActionKind::RunEvent,
            ImmortalActionKind::EnforceRoleplay,
            ImmortalActionKind::PossessMob,
        ],
        ward_tags: vec![
            "compassion".to_string(),
            "oathbound".to_string(),
            "rp_break".to_string(),
            "quest".to_string(),
            "event".to_string(),
            "possession".to_string(),
        ],
        lowered_agent_id: 965,
        max_empowerment_tier: 51,
    }
}

fn signal(id: &str, kind: ImmortalSignalKind, action: ImmortalActionKind) -> ImmortalSignal {
    let mut tags = vec!["compassion".to_string(), "oathbound".to_string()];
    match action {
        ImmortalActionKind::IssueQuest => tags.push("quest".to_string()),
        ImmortalActionKind::RunEvent => tags.push("event".to_string()),
        ImmortalActionKind::EnforceRoleplay => tags.push("rp_break".to_string()),
        ImmortalActionKind::PossessMob => tags.push("possession".to_string()),
        ImmortalActionKind::GrantEmpowerment => {}
    }
    ImmortalSignal {
        signal_id: id.to_string(),
        immortal_id: "immortal.luminara".to_string(),
        tick: 77,
        kind,
        requested_action: action,
        strength_milli: 900,
        rp_quality_milli: 850,
        source_cx_id: format!("cx.issue965.{id}"),
        target_character_id: "char.ashen.mender".to_string(),
        target_body_id: Some(42),
        possession_velocity: Some(FixedVec3::from_i32s(1, 0, 0)),
        tags,
        evidence_refs: vec![format!("evidence://issue965/{id}")],
    }
}

fn assert_code<T: std::fmt::Debug>(result: Result<T, EngineError>, code: &str) {
    let error = result.unwrap_err();
    assert_eq!(error.code(), code);
}
