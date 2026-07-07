use crate::{
    EngineError,
    rpg::{
        ASHEN_HUMAN_RACE_ID, AttributeBuildInput, AttributeScores, DerivedStatFormulaTable,
        RaceAccessRule, RaceClassAccess, RaceResistanceProfile, RaceSize, derive_character_stats,
        human_race_attribute_caps, human_race_spec, race_spec_readback, validate_race_spec,
    },
};

#[test]
fn issue999_human_race_spec_matches_source_facts_and_canon() {
    let spec = human_race_spec();
    let readback = race_spec_readback(&spec).unwrap();

    assert_eq!(readback.race_id, ASHEN_HUMAN_RACE_ID);
    assert_eq!(readback.display_name, "Human");
    assert_eq!(readback.player_facing_canon_name, "Human");
    assert_eq!(readback.source_issue, 999);
    assert_eq!(
        readback.stat_caps,
        AttributeScores::new(20, 20, 20, 20, 20, 20)
    );
    assert_eq!(readback.alignment, RaceAccessRule::Any);
    assert_eq!(readback.ethos, RaceAccessRule::Any);
    assert_eq!(readback.size, RaceSize::Medium);
    assert_eq!(readback.resistance_count, 0);
    assert_eq!(readback.vulnerability_count, 0);
    assert_eq!(readback.innate_ability_count, 0);
    assert!(!readback.infravision);
    assert_eq!(readback.class_access, RaceClassAccess::All);
    assert_eq!(readback.experience_penalty_percent, 0);
    assert_eq!(readback.hometown_count, 3);
    assert_eq!(readback.visual_renderer, "Rust/wgpu");
    assert_eq!(readback.animation_count, 8);
    assert_eq!(readback.race_spec_sha256.len(), 64);
}

#[test]
fn issue999_human_caps_feed_existing_attribute_pipeline() {
    let table = DerivedStatFormulaTable::mud_defaults();
    let input = AttributeBuildInput {
        character_id: "char.galdmere.wayfarer".to_string(),
        race_id: ASHEN_HUMAN_RACE_ID.to_string(),
        level: 5,
        base: AttributeScores::new(20, 20, 20, 20, 20, 20),
        race_caps: vec![human_race_attribute_caps()],
        modifiers: Vec::new(),
    };
    let readback = derive_character_stats(&input, &table).unwrap();

    assert_eq!(
        readback.race_caps,
        AttributeScores::new(20, 20, 20, 20, 20, 20)
    );
    assert_eq!(
        readback.effective_attributes,
        AttributeScores::new(20, 20, 20, 20, 20, 20)
    );
    assert!(readback.cap_clamps.is_empty());
    assert_eq!(readback.race_id, ASHEN_HUMAN_RACE_ID);
}

#[test]
fn issue999_human_race_spec_fail_closed_edges() {
    let mut wrong_schema = human_race_spec();
    wrong_schema.schema = "litd.rpg.race_spec.bad".to_string();
    assert_code(
        validate_race_spec(&wrong_schema),
        "LITD-RPG-STATS-INVALID-CONFIG",
    );

    let mut stale_renderer = human_race_spec();
    stale_renderer.visual.renderer = "g3n-native".to_string();
    assert_code(
        validate_race_spec(&stale_renderer),
        "LITD-RPG-STATS-INVALID-CONFIG",
    );

    let mut invalid_vision = human_race_spec();
    invalid_vision.vision.infravision_tiles = 6;
    assert_code(
        validate_race_spec(&invalid_vision),
        "LITD-RPG-STATS-INVALID-CONFIG",
    );

    let mut duplicate_resistance = human_race_spec();
    duplicate_resistance.resistances = vec![
        RaceResistanceProfile {
            resistance_id: "fire".to_string(),
            amount: 5,
        },
        RaceResistanceProfile {
            resistance_id: "fire".to_string(),
            amount: 7,
        },
    ];
    assert_code(
        validate_race_spec(&duplicate_resistance),
        "LITD-RPG-STATS-INVALID-CONFIG",
    );

    let mut missing_hometown = human_race_spec();
    missing_hometown.hometowns.clear();
    assert_code(
        validate_race_spec(&missing_hometown),
        "LITD-RPG-STATS-INVALID-CONFIG",
    );
}

fn assert_code(result: Result<(), EngineError>, code: &str) {
    let error = result.unwrap_err();
    assert_eq!(error.code(), code);
}
