use crate::{
    EngineError,
    rpg::{
        FactionLeaderActionKind, FactionLeaderCatalog, FactionLeaderEvaluationInput,
        FactionLeaderRules, FactionLeaderSignal, FactionLeaderSignalKind,
        FactionOrganizationDefinition, FactionOrganizationKind, FactionRankDefinition,
        RPG_FACTION_LEADER_SCHEMA, evaluate_faction_leader_signal,
    },
    rpg_themes_test_fixture::{happy_catalog, happy_input, happy_rules},
};

#[test]
fn issue966_accepts_all_faction_leader_action_kinds() {
    let decisions = [
        eval(signal(
            "signal.application",
            FactionLeaderSignalKind::Application,
            FactionLeaderActionKind::Recruit,
        )),
        eval(signal(
            "signal.induct",
            FactionLeaderSignalKind::SponsorSupport,
            FactionLeaderActionKind::Induct,
        )),
        eval(signal(
            "signal.objective",
            FactionLeaderSignalKind::WorldThreat,
            FactionLeaderActionKind::SetObjective,
        )),
        eval(signal(
            "signal.raid",
            FactionLeaderSignalKind::ItemOfPowerThreat,
            FactionLeaderActionKind::WageWarfare,
        )),
        eval(signal(
            "signal.reward",
            FactionLeaderSignalKind::LoyaltyReport,
            FactionLeaderActionKind::RewardLoyalty,
        )),
        eval(signal(
            "signal.rank",
            FactionLeaderSignalKind::RankReview,
            FactionLeaderActionKind::AdvanceRank,
        )),
    ]
    .map(Result::unwrap);

    assert!(decisions.iter().all(|decision| decision.accepted));
    assert!(
        decisions[0].lowered_effects[0]
            .recruit_invitation_id
            .is_some()
    );
    assert_eq!(decisions[1].lowered_effects[0].rank_after, Some(1));
    assert!(decisions[2].lowered_effects[0].objective_id.is_some());
    assert!(decisions[3].lowered_effects[0].raid_order_id.is_some());
    assert!(decisions[4].lowered_effects[0].reward_id.is_some());
    assert_eq!(decisions[5].lowered_effects[0].rank_after, Some(2));
    assert_eq!(decisions[5].lowered_effects[0].unlocked_power_ids.len(), 2);
    assert_eq!(
        decisions[3].lowered_effects[0]
            .leader_order
            .lowered_agent_id,
        966
    );
}

#[test]
fn issue966_refuses_valid_candidate_outside_organization_dogma() {
    let mut input = base_input(signal(
        "signal.theme_mismatch",
        FactionLeaderSignalKind::Application,
        FactionLeaderActionKind::Recruit,
    ));
    input
        .theme_input
        .declared_theme_tags
        .push("greed".to_string());

    let decision =
        evaluate_faction_leader_signal(&input, &FactionLeaderRules::mud_defaults()).unwrap();
    assert!(!decision.accepted);
    assert_eq!(decision.grade, "theme_mismatch");
    assert_eq!(decision.effect_count, 0);
    assert_eq!(
        decision.organization_theme_fit.forbidden_tags_present,
        vec!["greed".to_string()]
    );
}

#[test]
fn issue966_fails_closed_on_invalid_edges() {
    let mut duplicate = base_input(signal(
        "signal.duplicate",
        FactionLeaderSignalKind::Application,
        FactionLeaderActionKind::Recruit,
    ));
    duplicate
        .catalog
        .organizations
        .push(duplicate.catalog.organizations[0].clone());
    assert_code(
        evaluate_faction_leader_signal(&duplicate, &FactionLeaderRules::mud_defaults()),
        "LITD-RPG-FACTION-INVALID-CONFIG",
    );

    let mut duplicate_rank = base_input(signal(
        "signal.duplicate_rank",
        FactionLeaderSignalKind::Application,
        FactionLeaderActionKind::Recruit,
    ));
    let rank_clone = duplicate_rank.catalog.organizations[0].ranks[0].clone();
    duplicate_rank.catalog.organizations[0]
        .ranks
        .push(rank_clone);
    assert_code(
        evaluate_faction_leader_signal(&duplicate_rank, &FactionLeaderRules::mud_defaults()),
        "LITD-RPG-FACTION-INVALID-CONFIG",
    );

    let mut outside_ward = base_input(signal(
        "signal.outside",
        FactionLeaderSignalKind::Application,
        FactionLeaderActionKind::Recruit,
    ));
    outside_ward.signal.tags.push("forbidden".to_string());
    assert_code(
        evaluate_faction_leader_signal(&outside_ward, &FactionLeaderRules::mud_defaults()),
        "LITD-RPG-FACTION-INVALID-CONFIG",
    );

    let mut missing_item = base_input(signal(
        "signal.missing_item",
        FactionLeaderSignalKind::ItemOfPowerThreat,
        FactionLeaderActionKind::WageWarfare,
    ));
    missing_item.signal.target_item_id = None;
    assert_code(
        evaluate_faction_leader_signal(&missing_item, &FactionLeaderRules::mud_defaults()),
        "LITD-RPG-FACTION-INVALID-CONFIG",
    );

    let mut disallowed = base_input(signal(
        "signal.disallowed",
        FactionLeaderSignalKind::WorldThreat,
        FactionLeaderActionKind::SetObjective,
    ));
    disallowed.catalog.organizations[0].allowed_actions = vec![FactionLeaderActionKind::Recruit];
    assert_code(
        evaluate_faction_leader_signal(&disallowed, &FactionLeaderRules::mud_defaults()),
        "LITD-RPG-FACTION-INVALID-CONFIG",
    );
}

fn eval(
    signal: FactionLeaderSignal,
) -> Result<crate::rpg::FactionLeaderDecisionReadback, EngineError> {
    evaluate_faction_leader_signal(&base_input(signal), &FactionLeaderRules::mud_defaults())
}

fn base_input(signal: FactionLeaderSignal) -> FactionLeaderEvaluationInput {
    FactionLeaderEvaluationInput {
        catalog: catalog(),
        theme_catalog: happy_catalog(),
        theme_rules: happy_rules(),
        theme_input: happy_input(),
        signal,
    }
}

fn catalog() -> FactionLeaderCatalog {
    FactionLeaderCatalog {
        schema: RPG_FACTION_LEADER_SCHEMA.to_string(),
        catalog_id: "catalog.issue966.faction_leaders".to_string(),
        organizations: vec![
            organization(
                "organization.dawnward",
                "Dawnward",
                966,
                Some("religion.dawn_court"),
                Some("item.dawn_standard"),
                vec!["organization.onyx"].as_slice(),
            ),
            organization(
                "organization.onyx",
                "Onyx Compact",
                1966,
                None,
                Some("item.onyx_crown"),
                vec!["organization.dawnward"].as_slice(),
            ),
        ],
    }
}

fn organization(
    id: &str,
    name: &str,
    leader_agent_id: u32,
    religion_id: Option<&str>,
    item_of_power_id: Option<&str>,
    enemies: &[&str],
) -> FactionOrganizationDefinition {
    FactionOrganizationDefinition {
        organization_id: id.to_string(),
        display_name: name.to_string(),
        organization_kind: FactionOrganizationKind::Cabal,
        leader_agent_id,
        leader_display_name: format!("{name} Voice"),
        religion_id: religion_id.map(str::to_string),
        home_region_id: format!("region.{id}.sanctum"),
        item_of_power_id: item_of_power_id.map(str::to_string),
        allowed_actions: vec![
            FactionLeaderActionKind::Recruit,
            FactionLeaderActionKind::Induct,
            FactionLeaderActionKind::SetObjective,
            FactionLeaderActionKind::WageWarfare,
            FactionLeaderActionKind::RewardLoyalty,
            FactionLeaderActionKind::AdvanceRank,
        ],
        ward_tags: ids(&[
            "compassion",
            "oathbound",
            "recruit",
            "objective",
            "warfare",
            "loyalty",
            "rank",
        ]),
        required_theme_tags: ids(&["compassion", "oathbound"]),
        forbidden_theme_tags: ids(&["greed"]),
        ranks: vec![
            rank(1, "Initiate", 700, 0, &["cabal.power.sanctuary"]),
            rank(
                2,
                "Standard Bearer",
                800,
                700,
                &["cabal.power.rally", "cabal.power.siege_blessing"],
            ),
        ],
        enemy_organization_ids: ids(enemies),
    }
}

fn rank(rank: u16, title: &str, rp: u16, loyalty: u16, powers: &[&str]) -> FactionRankDefinition {
    FactionRankDefinition {
        rank,
        title: title.to_string(),
        min_rp_quality_milli: rp,
        min_loyalty_milli: loyalty,
        power_ids: ids(powers),
    }
}

fn signal(
    id: &str,
    kind: FactionLeaderSignalKind,
    action: FactionLeaderActionKind,
) -> FactionLeaderSignal {
    let mut tags = ids(&["compassion", "oathbound"]);
    match action {
        FactionLeaderActionKind::Recruit | FactionLeaderActionKind::Induct => {
            tags.push("recruit".to_string());
        }
        FactionLeaderActionKind::SetObjective => tags.push("objective".to_string()),
        FactionLeaderActionKind::WageWarfare => tags.push("warfare".to_string()),
        FactionLeaderActionKind::RewardLoyalty => tags.push("loyalty".to_string()),
        FactionLeaderActionKind::AdvanceRank => tags.push("rank".to_string()),
    }
    FactionLeaderSignal {
        signal_id: id.to_string(),
        organization_id: "organization.dawnward".to_string(),
        tick: 77,
        kind,
        requested_action: action,
        strength_milli: 900,
        rp_quality_milli: 850,
        loyalty_milli: 760,
        source_cx_id: format!("cx.issue966.{id}"),
        target_character_id: "char.ashen.mender".to_string(),
        target_organization_id: (action == FactionLeaderActionKind::WageWarfare)
            .then(|| "organization.onyx".to_string()),
        target_item_id: (action == FactionLeaderActionKind::WageWarfare)
            .then(|| "item.onyx_crown".to_string()),
        current_rank: matches!(
            action,
            FactionLeaderActionKind::RewardLoyalty | FactionLeaderActionKind::AdvanceRank
        )
        .then_some(1),
        requested_rank: (action == FactionLeaderActionKind::AdvanceRank).then_some(2),
        tags,
        evidence_refs: vec![format!("evidence://issue966/{id}")],
    }
}

fn ids(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}

fn assert_code<T: std::fmt::Debug>(result: Result<T, EngineError>, code: &str) {
    let error = result.unwrap_err();
    assert_eq!(error.code(), code);
}
