use std::collections::BTreeMap;

use super::*;

fn paladin_props() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("object.display_name".to_string(), "Paladin".to_string()),
        ("object.rawcode".to_string(), "Hpal".to_string()),
        ("hero.primary".to_string(), "str".to_string()),
        ("hero.strength".to_string(), "22".to_string()),
        ("hero.agility".to_string(), "13".to_string()),
        ("hero.intelligence".to_string(), "17".to_string()),
        ("hero.str_per_level".to_string(), "3".to_string()),
        ("hero.agi_per_level".to_string(), "2".to_string()),
        ("hero.int_per_level".to_string(), "2".to_string()),
        ("stats.hit_points".to_string(), "100".to_string()),
        ("stats.mana".to_string(), "0".to_string()),
        ("stats.armor".to_string(), "0".to_string()),
        (
            "hero.abilities".to_string(),
            "ability.holy_light|ability.divine_shield|ability.resurrection".to_string(),
        ),
        ("hero.max_level".to_string(), "10".to_string()),
    ])
}

#[test]
fn spawns_with_level_one_derived_stats() {
    let data = HeroData::lower("hero.paladin", &paladin_props()).unwrap();
    let state = HeroState::spawn(&data);
    assert_eq!(state.level, 1);
    assert_eq!(state.ability_points, 1);
    assert_eq!(state.max_hit_points(&data), 650); // 100 + 22*25
    assert_eq!(state.max_mana(&data), 255); // 17*15
    assert_eq!(state.bonus_armor(&data), 1); // 13/7
    assert_eq!(state.attack_damage_bonus(&data), 22); // primary = STR
    assert_eq!(state.current_hit_points, 650);
}

#[test]
fn xp_curve_crosses_multiple_levels() {
    let data = HeroData::lower("hero.paladin", &paladin_props()).unwrap();
    assert_eq!(data.xp_required_for_level(2), 100);
    assert_eq!(data.xp_required_for_level(3), 300);
    assert_eq!(data.xp_required_for_level(4), 600);
    let mut state = HeroState::spawn(&data);
    let readback = award_xp(&data, &mut state, 350);
    assert_eq!(readback.levels_gained, 2);
    assert_eq!(readback.level, 3);
    assert_eq!(readback.strength, 28); // 22 + 2*3
    assert_eq!(readback.agility, 17); // 13 + 2*2
    assert_eq!(readback.intelligence, 21); // 17 + 2*2
    assert_eq!(readback.ability_points, 3); // 1 + 2
    assert_eq!(readback.derived.max_hit_points, 800); // 100 + 28*25
    assert_eq!(readback.derived.attack_damage_bonus, 28);
}

#[test]
fn max_level_caps_leveling() {
    let data = HeroData::lower("hero.paladin", &paladin_props()).unwrap();
    let mut state = HeroState::spawn(&data);
    let readback = award_xp(&data, &mut state, 10_000_000);
    assert_eq!(readback.level, 10);
    // spawn point (1) + 9 level-ups = 10 ability points.
    assert_eq!(readback.ability_points, 10);
}

#[test]
fn learn_ability_spends_a_point() {
    let data = HeroData::lower("hero.paladin", &paladin_props()).unwrap();
    let mut state = HeroState::spawn(&data);
    learn_ability(&data, &mut state, "ability.holy_light").unwrap();
    assert_eq!(state.ability_points, 0);
    assert_eq!(
        state.learned_abilities,
        vec!["ability.holy_light".to_string()]
    );
}

#[test]
fn learn_ability_rejects_unknown_already_learned_and_no_points() {
    let data = HeroData::lower("hero.paladin", &paladin_props()).unwrap();
    let mut state = HeroState::spawn(&data);
    assert!(learn_ability(&data, &mut state, "ability.fireball").is_err()); // not learnable
    learn_ability(&data, &mut state, "ability.holy_light").unwrap();
    assert!(learn_ability(&data, &mut state, "ability.holy_light").is_err()); // already learned
    assert!(learn_ability(&data, &mut state, "ability.divine_shield").is_err()); // no points
}

#[test]
fn death_and_revive_restore_full_pools() {
    let data = HeroData::lower("hero.paladin", &paladin_props()).unwrap();
    let mut state = HeroState::spawn(&data);
    award_xp(&data, &mut state, 350); // level 3, 800 max hp
    apply_damage(&mut state, 10_000);
    assert!(!state.alive);
    assert_eq!(state.current_hit_points, 0);
    let readback = revive(&data, &mut state);
    assert!(readback.was_dead);
    assert!(readback.alive);
    assert_eq!(readback.revived_hit_points, 800);
    assert_eq!(readback.revived_mana, 315); // 21*15
}

#[test]
fn invalid_primary_attribute_is_rejected() {
    let mut props = paladin_props();
    props.insert("hero.primary".to_string(), "luck".to_string());
    assert!(HeroData::lower("hero.bad", &props).is_err());
}

#[test]
fn missing_base_strength_is_rejected() {
    let mut props = paladin_props();
    props.remove("hero.strength");
    assert!(HeroData::lower("hero.bad", &props).is_err());
}
