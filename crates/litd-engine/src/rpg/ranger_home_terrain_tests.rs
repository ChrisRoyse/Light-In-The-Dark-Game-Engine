use crate::{
    calyx_content::{EngineCalyxContentStore, EngineContentKind},
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
    rpg::{
        ASHKIN_DEEP_RACE_ID, CLOUD_GIANT_RACE_ID, DEEP_KIN_RACE_ID, DWARF_RACE_ID,
        FIRE_GIANT_RACE_ID, RPG_RANGER_HOME_TERRAIN_SCHEMA, STORM_GIANT_RACE_ID,
        TERRAIN_BEDOUIN_ID, TERRAIN_CAVERNDWELLER_ID, TERRAIN_FORESTER_ID, TERRAIN_MARINER_ID,
        TERRAIN_MARSHDWELLER_ID, TERRAIN_MOUNTAINEER_ID, TERRAIN_PLAINSRUNNER_ID, TERRAIN_TAG_CITY,
        TERRAIN_TAG_PLAINS, build_ranger_home_terrain_readback, choose_home_terrain,
        evaluate_home_terrain, persist_and_lower_rpg_authored_content, ranger_home_terrain_catalog,
        ranger_home_terrain_content_records,
    },
    rpg_ranger_home_terrain_test_fixture::{
        PLAINSRUNNER_GAINED, PLAINSRUNNER_LOST, ashen_reach_ranger_home_terrain_catalog,
        plainsrunner_spec,
    },
};

#[cfg(feature = "full-tests")]
#[test]
fn issue1612_catalog_has_seven_terrains() {
    let catalog = ashen_reach_ranger_home_terrain_catalog();
    let readback = build_ranger_home_terrain_readback().unwrap();
    assert_eq!(readback.schema, RPG_RANGER_HOME_TERRAIN_SCHEMA);
    assert_eq!(readback.terrain_count, 7);
    assert_eq!(catalog.terrains.len(), 7);
    assert_eq!(
        readback.terrain_ids,
        vec![
            TERRAIN_FORESTER_ID,
            TERRAIN_PLAINSRUNNER_ID,
            TERRAIN_BEDOUIN_ID,
            TERRAIN_MOUNTAINEER_ID,
            TERRAIN_CAVERNDWELLER_ID,
            TERRAIN_MARSHDWELLER_ID,
            TERRAIN_MARINER_ID,
        ]
    );
    assert_eq!(readback.named_constraint_race_count, 4);
    assert_eq!(readback.ranger_access_race_count, 14);
    assert_eq!(readback.closed_race_count, 7);
    assert_eq!(readback.catalog_sha256.len(), 64);
}

#[cfg(feature = "full-tests")]
#[test]
fn issue1612_named_race_constraints_fail_closed() {
    let catalog = ranger_home_terrain_catalog();

    choose_home_terrain(&catalog, ASHKIN_DEEP_RACE_ID, TERRAIN_MARSHDWELLER_ID).unwrap();
    choose_home_terrain(&catalog, ASHKIN_DEEP_RACE_ID, TERRAIN_CAVERNDWELLER_ID).unwrap();
    assert_illegal(ASHKIN_DEEP_RACE_ID, TERRAIN_FORESTER_ID);
    assert_illegal(ASHKIN_DEEP_RACE_ID, TERRAIN_PLAINSRUNNER_ID);
    assert_illegal(ASHKIN_DEEP_RACE_ID, TERRAIN_MARINER_ID);

    choose_home_terrain(&catalog, STORM_GIANT_RACE_ID, TERRAIN_MARINER_ID).unwrap();
    assert_illegal(STORM_GIANT_RACE_ID, TERRAIN_FORESTER_ID);
    assert_illegal(STORM_GIANT_RACE_ID, TERRAIN_BEDOUIN_ID);

    choose_home_terrain(&catalog, FIRE_GIANT_RACE_ID, TERRAIN_BEDOUIN_ID).unwrap();
    choose_home_terrain(&catalog, FIRE_GIANT_RACE_ID, TERRAIN_CAVERNDWELLER_ID).unwrap();
    assert_illegal(FIRE_GIANT_RACE_ID, TERRAIN_MARINER_ID);

    choose_home_terrain(&catalog, DEEP_KIN_RACE_ID, TERRAIN_MOUNTAINEER_ID).unwrap();
    choose_home_terrain(&catalog, DEEP_KIN_RACE_ID, TERRAIN_CAVERNDWELLER_ID).unwrap();
    assert_illegal(DEEP_KIN_RACE_ID, TERRAIN_MARSHDWELLER_ID);

    assert_illegal(DWARF_RACE_ID, TERRAIN_FORESTER_ID);
    assert_illegal(CLOUD_GIANT_RACE_ID, TERRAIN_FORESTER_ID);
}

#[cfg(feature = "full-tests")]
#[test]
fn issue1612_plainsrunner_swap_lists_match_issue() {
    let catalog = ashen_reach_ranger_home_terrain_catalog();
    let plains = plainsrunner_spec(&catalog);
    assert_eq!(plains.terrain_id, TERRAIN_PLAINSRUNNER_ID);
    assert_eq!(plains.terrain_tag, TERRAIN_TAG_PLAINS);
    assert_eq!(
        plains
            .lost_ability_ids
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        PLAINSRUNNER_LOST
    );
    assert_eq!(
        plains
            .gained_ability_ids
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        PLAINSRUNNER_GAINED
    );
}

#[cfg(feature = "full-tests")]
#[test]
fn issue1612_persists_and_reads_back_from_calyx() {
    let catalog = ranger_home_terrain_catalog();
    let records = ranger_home_terrain_content_records(&catalog).unwrap();
    assert_eq!(records.len(), 8);
    let (store, _vault) = content_store("ranger-home-terrain");
    let lowered = persist_and_lower_rpg_authored_content(&store, &records).unwrap();
    assert_eq!(lowered.row_count, 8);

    for record in &records {
        let row = store
            .get_content_for_editor(record.kind, &record.id)
            .unwrap();
        assert_eq!(row.kind, EngineContentKind::Terrain);
        assert_eq!(row.id, record.id);
        assert_eq!(
            row.source_path,
            format!("editor://rpg/ashen_reach/ranger_home_terrain/{}", record.id)
        );
        assert_eq!(row.input_sha256.len(), 64);
        eprintln!(
            "issue1612 Aster readback kind={} id={} source_path={} sha256={}",
            row.kind.as_str(),
            row.id,
            row.source_path,
            row.input_sha256
        );
    }

    let plains = store
        .get_content_for_editor(EngineContentKind::Terrain, TERRAIN_PLAINSRUNNER_ID)
        .unwrap();
    assert_eq!(plains.payload["surface_kind"], "ranger_home_terrain");
    assert_eq!(plains.payload["terrain_tag"], TERRAIN_TAG_PLAINS);
    assert_eq!(plains.payload["lost_ability_ids"][0], "snare");
}

#[cfg(feature = "full-tests")]
#[test]
fn issue1612_evaluate_home_terrain_plains_vs_city() {
    let plains = evaluate_home_terrain(TERRAIN_TAG_PLAINS, TERRAIN_PLAINSRUNNER_ID).unwrap();
    assert!(plains.familiarity_active);
    assert_eq!(plains.terrain_tag, TERRAIN_TAG_PLAINS);
    assert_eq!(plains.standing_tag, TERRAIN_TAG_PLAINS);

    let city = evaluate_home_terrain(TERRAIN_TAG_CITY, TERRAIN_PLAINSRUNNER_ID).unwrap();
    assert!(!city.familiarity_active);
    assert_eq!(city.standing_tag, TERRAIN_TAG_CITY);
    assert_eq!(city.terrain_tag, TERRAIN_TAG_PLAINS);
}

fn assert_illegal(race_id: &str, terrain_id: &str) {
    let catalog = ranger_home_terrain_catalog();
    let error = choose_home_terrain(&catalog, race_id, terrain_id).unwrap_err();
    assert_eq!(error.code(), "LITD-RPG-STATS-INVALID-CONFIG");
    let text = error.to_string();
    assert!(text.contains(race_id), "{text}");
    assert!(text.contains(terrain_id), "{text}");
    assert!(text.contains("legal_terrain_ids="), "{text}");
}

fn content_store(label: &str) -> (EngineCalyxContentStore, crate::test_temp::TestTempDir) {
    let vault_dir = crate::test_temp::TestTempDir::new(&format!("issue1612-{label}"));
    let database =
        EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir)).unwrap();
    (
        crate::calyx_content_tests::default_fixture_content_store(database, label),
        vault_dir,
    )
}
