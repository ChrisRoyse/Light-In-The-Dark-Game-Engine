use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    EngineError,
    calyx_content::{EngineCalyxContentStore, EngineContentKind},
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
    rpg::{
        ASHEN_HUMAN_RACE_ID, AttributeBuildInput, AttributeScores, DerivedStatFormulaTable,
        RaceAccessRule, RaceClassAccess, RaceResistanceProfile, RaceSize, derive_character_stats,
        persist_and_lower_rpg_authored_content, race_spec_content_records, race_spec_readback,
        validate_race_spec, validate_rpg_authored_content_records,
    },
    rpg_race_specs_test_fixture::{human_race_attribute_caps, human_race_spec},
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
fn issue999_human_race_spec_persists_as_authored_calyx_content() {
    let spec = human_race_spec();
    let records = race_spec_content_records(&spec).unwrap();
    let validation = validate_rpg_authored_content_records(&records).unwrap();
    let (store, _vault) = content_store("human-race-spec");
    let lowered = persist_and_lower_rpg_authored_content(&store, &records).unwrap();
    let row = store
        .get_content_for_editor(records[0].kind, &records[0].id)
        .unwrap();

    assert_eq!(records.len(), 1);
    assert_eq!(validation.record_count, 1);
    assert!(validation.all_editor_authored_sources);
    assert!(validation.no_builtin_map_runtime);
    assert!(records[0].anchors.is_empty());
    assert_eq!(row.kind, EngineContentKind::Unit);
    assert_eq!(row.id, ASHEN_HUMAN_RACE_ID);
    assert_eq!(row.payload["surface_kind"], "race_spec");
    assert_eq!(row.payload["race_id"], ASHEN_HUMAN_RACE_ID);
    assert_eq!(
        row.payload["stat_caps"],
        serde_json::json!(AttributeScores::new(20, 20, 20, 20, 20, 20))
    );
    assert_ne!(row.payload["built_in_map_required"], true);
    assert_ne!(row.payload["grants_map_or_minimap"], true);
    assert_ne!(row.payload["grants_gps_markers"], true);
    assert!(
        row.source_path
            .starts_with("editor://rpg/ashen_reach/race_specs/")
    );
    assert_eq!(lowered.row_count, 1);
    assert_eq!(lowered.entities[0].surface_kind, "race_spec");
    assert!(lowered.entities[0].lowered_field_count > 0);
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

fn content_store(label: &str) -> (EngineCalyxContentStore, PathBuf) {
    let vault_dir = unique_vault_dir(label);
    let database =
        EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir)).unwrap();
    (
        crate::calyx_content_tests::default_fixture_content_store(database, label),
        vault_dir,
    )
}

fn unique_vault_dir(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "litd-issue999-{label}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&root);
    root
}
