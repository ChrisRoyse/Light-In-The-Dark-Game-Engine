//! #820 hero system - author -> persist -> readback -> in-sim behaviour FSV.
//!
//! Authors a WC3-style hero (STR/AGI/INT primary attribute, per-level growth,
//! learnable abilities) as an editor property bag, persists it, reads it BACK,
//! lowers through `litd_engine::object_runtime::hero`, then drives the full hero
//! life-cycle: spawn -> derived stats -> XP/level-ups -> learn ability -> death
//! -> revive.

use std::collections::BTreeMap;

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    object_runtime::hero::{HeroData, HeroState, apply_damage, award_xp, learn_ability, revive},
};
use serde_json::{Value, json};

type Bag = BTreeMap<String, String>;
type Doc = BTreeMap<String, Bag>;

fn bag(pairs: &[(&str, &str)]) -> Bag {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn paladin() -> Bag {
    bag(&[
        ("object.display_name", "Paladin"),
        ("object.rawcode", "Hpal"),
        ("hero.primary", "str"),
        ("hero.strength", "22"),
        ("hero.agility", "13"),
        ("hero.intelligence", "17"),
        ("hero.str_per_level", "3"),
        ("hero.agi_per_level", "2"),
        ("hero.int_per_level", "2"),
        ("stats.hit_points", "100"),
        ("stats.mana", "0"),
        ("stats.armor", "0"),
        (
            "hero.abilities",
            "ability.holy_light|ability.divine_shield|ability.resurrection",
        ),
        ("hero.max_level", "10"),
    ])
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue820_hero_system_runtime")?;

    // author -> persist -> readback.
    let authored: Doc = BTreeMap::from([("hero.paladin".to_string(), paladin())]);
    let document = json!({ "schema": "litd.editor.object_document.v1", "objects": authored });
    let persisted = run.write_json_artifact("authored-object-document.json", &document)?;
    let read_objects: Doc = serde_json::from_value(persisted.json["objects"].clone())?;
    let data = HeroData::lower("hero.paladin", &read_objects["hero.paladin"])?;

    // in-sim life-cycle.
    let mut state = HeroState::spawn(&data);
    let spawn = json!({
        "level": state.level,
        "max_hit_points": state.max_hit_points(&data),
        "max_mana": state.max_mana(&data),
        "bonus_armor": state.bonus_armor(&data),
        "attack_damage_bonus": state.attack_damage_bonus(&data),
        "ability_points": state.ability_points,
    });
    let level_up = award_xp(&data, &mut state, 350);
    learn_ability(&data, &mut state, "ability.holy_light")?;
    let ability_points_after_learn = state.ability_points;
    apply_damage(&mut state, 10_000);
    let died = !state.alive;
    let revived = revive(&data, &mut state);

    let report = json!({
        "schema": "litd.issue820.hero_system_runtime_fsv.v1",
        "issue": 820,
        "source_of_truth": {
            "authored_document": persisted.path.display().to_string(),
            "authored_sha256": persisted.sha256,
            "report_path": run.report_path().display().to_string(),
        },
        "lowered_hero": data,
        "expected_actuals": {
            "spawn_max_hp": spawn["max_hit_points"],
            "spawn_mana": spawn["max_mana"],
            "spawn_damage_bonus": spawn["attack_damage_bonus"],
            "levels_gained": level_up.levels_gained as i64,
            "level_after_xp": level_up.level as i64,
            "strength_after_xp": level_up.strength,
            "hp_after_xp": level_up.derived.max_hit_points,
            "ability_points_after_learn": ability_points_after_learn as i64,
            "died": died,
            "revived_hp": revived.revived_hit_points,
            "revived_mana": revived.revived_mana,
            "alive_after_revive": revived.alive,
        },
        "happy_path": { "spawn": spawn, "level_up": level_up, "revive": revived },
        "edges": [
            edge("invalid_primary", "hero.bad_primary", with(paladin(), "hero.primary", "luck"))?,
            edge("missing_strength", "hero.no_str", without(paladin(), "hero.strength"))?,
            learn_edge()?,
        ],
    });

    require_i64(&report["expected_actuals"]["spawn_max_hp"], 650)?;
    require_i64(&report["expected_actuals"]["spawn_mana"], 255)?;
    require_i64(&report["expected_actuals"]["spawn_damage_bonus"], 22)?;
    require_i64(&report["expected_actuals"]["levels_gained"], 2)?;
    require_i64(&report["expected_actuals"]["level_after_xp"], 3)?;
    require_i64(&report["expected_actuals"]["strength_after_xp"], 28)?;
    require_i64(&report["expected_actuals"]["hp_after_xp"], 800)?;
    require_i64(&report["expected_actuals"]["ability_points_after_learn"], 2)?;
    require_i64(&report["expected_actuals"]["revived_hp"], 800)?;
    require_i64(&report["expected_actuals"]["revived_mana"], 315)?;
    require_bool(&report["expected_actuals"]["died"], true)?;
    require_bool(&report["expected_actuals"]["alive_after_revive"], true)?;

    let readback = run.write_report(&report)?;
    println!(
        "ISSUE820_HERO_SYSTEM_FSV report={} sha256={} authored={} spawn_hp={} level={} str={} hp={} revived_hp={} edges={}",
        readback.path.display(),
        readback.sha256,
        persisted.sha256,
        spawn["max_hit_points"],
        level_up.level,
        level_up.strength,
        level_up.derived.max_hit_points,
        revived.revived_hit_points,
        readback.json["edges"]
            .as_array()
            .map(Vec::len)
            .unwrap_or_default(),
    );
    Ok(())
}

fn with(mut props: Bag, key: &str, value: &str) -> Bag {
    props.insert(key.to_string(), value.to_string());
    props
}

fn without(mut props: Bag, key: &str) -> Bag {
    props.remove(key);
    props
}

fn edge(case: &str, id: &str, props: Bag) -> Result<Value, Box<dyn std::error::Error>> {
    let error = match HeroData::lower(id, &props) {
        Ok(_) => return Err(format!("edge {case}: expected malformed hero to fail").into()),
        Err(error) => error,
    };
    Ok(json!({ "case": case, "error_code": error.code(), "error": error.to_string() }))
}

// Learning an ability the hero cannot learn must fail loud with state unchanged.
fn learn_edge() -> Result<Value, Box<dyn std::error::Error>> {
    let data = HeroData::lower("hero.paladin", &paladin())?;
    let mut state = HeroState::spawn(&data);
    let error = match learn_ability(&data, &mut state, "ability.fireball") {
        Ok(()) => return Err("edge learn_unknown: expected learn to fail".into()),
        Err(error) => error,
    };
    Ok(json!({
        "case": "learn_unknown_ability",
        "error_code": error.code(),
        "error": error.to_string(),
        "ability_points_unchanged": state.ability_points == 1,
    }))
}

fn require_i64(value: &Value, expected: i64) -> Result<(), Box<dyn std::error::Error>> {
    match value.as_i64() {
        Some(actual) if actual == expected => Ok(()),
        actual => Err(format!("expected {expected}, got {actual:?}").into()),
    }
}

fn require_bool(value: &Value, expected: bool) -> Result<(), Box<dyn std::error::Error>> {
    match value.as_bool() {
        Some(actual) if actual == expected => Ok(()),
        actual => Err(format!("expected {expected}, got {actual:?}").into()),
    }
}
