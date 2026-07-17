//! #1837 single-source-of-truth drift guard. Persist-time property validation must clamp at
//! EXACTLY the numeric bound the field-module (lowering-time) constant defines. Each case asserts
//! the persist validator ACCEPTS the constant value and REJECTS `constant + 1`, so the boundary is
//! pinned to the shared constant. Mutation evidence: replace any persist-time arm's constant with
//! a hardcoded literal (sever the import) and the matching assertion goes red -- proving the two
//! validators cannot silently drift apart.

use super::validate_known_property_value;
use crate::object_editor::{
    ABILITY_COOLDOWN_MS_MAX, ABILITY_DURATION_MS_MAX, ABILITY_MANA_COST_MAX, HERO_ATTR_BASE_MAX,
    HERO_ATTR_GAIN_MILLI_MAX, HERO_REVIVE_COST_MAX, HERO_REVIVE_TIME_MAX, UNIT_ARMOR_MAX,
    UNIT_ATTACK_COOLDOWN_MAX, UNIT_BUILD_TIME_MAX, UNIT_ECON_COST_MAX, UNIT_HIT_POINTS_MAX,
    UNIT_MANA_MAX, UNIT_MOVE_SPEED_MAX,
};

/// Assert the persist-time validator accepts `max` and rejects `max + 1` for `key`.
fn assert_upper_bound(key: &str, max: u32) {
    assert!(
        validate_known_property_value("test", key, &max.to_string()).is_ok(),
        "persist validation must accept the shared upper bound for {key} ({max})"
    );
    assert!(
        validate_known_property_value("test", key, &(max + 1).to_string()).is_err(),
        "persist validation must reject one past the shared upper bound for {key} ({max})"
    );
}

#[test]
fn persist_ability_bounds_match_field_module_constants() {
    assert_upper_bound("ability.mana_cost", ABILITY_MANA_COST_MAX);
    assert_upper_bound("ability.cooldown_ms", ABILITY_COOLDOWN_MS_MAX);
    assert_upper_bound("ability.duration_ms", ABILITY_DURATION_MS_MAX);
}

#[test]
fn persist_hero_bounds_match_field_module_constants() {
    assert_upper_bound("hero.str_base", HERO_ATTR_BASE_MAX);
    assert_upper_bound("hero.str_gain_milli", HERO_ATTR_GAIN_MILLI_MAX);
    assert_upper_bound("hero.revive_base_time_secs", HERO_REVIVE_TIME_MAX);
    assert_upper_bound("hero.revive_base_cost_gold", HERO_REVIVE_COST_MAX);
}

#[test]
fn persist_unit_bounds_match_field_module_constants() {
    assert_upper_bound("stats.mana", UNIT_MANA_MAX);
    assert_upper_bound("stats.armor", UNIT_ARMOR_MAX);
    assert_upper_bound("stats.hit_points", UNIT_HIT_POINTS_MAX);
    assert_upper_bound("stats.move_speed", UNIT_MOVE_SPEED_MAX);
    assert_upper_bound("combat.attack_cooldown_ms", UNIT_ATTACK_COOLDOWN_MAX);
    assert_upper_bound("economy.gold_cost", UNIT_ECON_COST_MAX);
    assert_upper_bound("economy.build_time_secs", UNIT_BUILD_TIME_MAX);
}
