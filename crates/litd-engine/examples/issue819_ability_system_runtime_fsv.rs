//! #819 ability system - author -> persist -> readback -> in-sim behaviour FSV.
//!
//! Authors passive / active / autocast abilities plus a base-ability template and
//! a derived (templated) ability as editor property bags, persists them, reads
//! them BACK, lowers through `litd_engine::object_runtime::ability`, and exercises
//! passive application, a single active cast, and a full autocast run.

use std::collections::BTreeMap;

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    object_runtime::ability::{
        AbilityData, CasterState, cast, simulate_autocast, template_ability,
    },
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

fn firebolt() -> Bag {
    bag(&[
        ("object.display_name", "Firebolt"),
        ("object.rawcode", "AHfb"),
        ("ability.kind", "active"),
        ("ability.effect", "damage"),
        ("ability.magnitude", "80"),
        ("ability.mana_cost", "35"),
        ("ability.cooldown_ticks", "3"),
    ])
}

fn defend() -> Bag {
    bag(&[
        ("object.display_name", "Defend"),
        ("object.rawcode", "Adef"),
        ("ability.kind", "passive"),
        ("ability.effect", "armor_bonus"),
        ("ability.magnitude", "5"),
    ])
}

fn greater_override() -> Bag {
    bag(&[
        ("object.display_name", "Greater Firebolt"),
        ("object.base_id", "ability.firebolt"),
        ("ability.kind", "autocast"),
        ("ability.magnitude", "140"),
    ])
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue819_ability_system_runtime")?;

    // author -> persist. The greater firebolt is authored as base+override.
    let greater = template_ability(&firebolt(), &greater_override());
    let authored: Doc = BTreeMap::from([
        ("ability.firebolt".to_string(), firebolt()),
        ("ability.defend".to_string(), defend()),
        ("ability.firebolt_greater".to_string(), greater),
    ]);
    let document = json!({ "schema": "litd.editor.object_document.v1", "objects": authored });
    let persisted = run.write_json_artifact("authored-object-document.json", &document)?;

    // readback -> lower.
    let read_objects: Doc = serde_json::from_value(persisted.json["objects"].clone())?;
    let firebolt = AbilityData::lower("ability.firebolt", &read_objects["ability.firebolt"])?;
    let defend = AbilityData::lower("ability.defend", &read_objects["ability.defend"])?;
    let greater = AbilityData::lower(
        "ability.firebolt_greater",
        &read_objects["ability.firebolt_greater"],
    )?;

    // in-sim: passive on a 2-armor holder, one active cast, an autocast run.
    let (armor_after, _) = defend.apply_passive(2, 0);
    let mut single_caster = CasterState::new(100);
    let single_cast = cast(&firebolt, &mut single_caster, 300, 1);
    let mut auto_caster = CasterState::new(200);
    let autocast = simulate_autocast(&greater, &mut auto_caster, 1_000, 20);

    let report = json!({
        "schema": "litd.issue819.ability_system_runtime_fsv.v1",
        "issue": 819,
        "source_of_truth": {
            "authored_document": persisted.path.display().to_string(),
            "authored_sha256": persisted.sha256,
            "report_path": run.report_path().display().to_string(),
        },
        "lowered_abilities": { "firebolt": firebolt, "defend": defend, "greater": greater },
        "expected_actuals": {
            "passive_armor_after": armor_after,
            "single_target_hp_after": single_cast.target_hp_after,
            "single_mana_after": single_cast.mana_after,
            "single_cooldown": single_caster.cooldown_remaining as i64,
            "greater_magnitude": greater.magnitude,
            "greater_inherited_mana_cost": greater.mana_cost,
            "autocast_casts": autocast.casts_landed as i64,
            "autocast_mana_final": autocast.mana_final,
            "autocast_target_hp_final": autocast.target_hp_final,
        },
        "happy_path": { "single_cast": single_cast, "autocast": autocast },
        "edges": [
            edge("invalid_kind", "ability.bad_kind", with(firebolt_bag(), "ability.kind", "toggle"))?,
            edge("missing_effect", "ability.bad_effect", without(firebolt_bag(), "ability.effect"))?,
            edge("zero_magnitude", "ability.bad_mag", with(firebolt_bag(), "ability.magnitude", "0"))?,
        ],
    });

    require_i64(&report["expected_actuals"]["passive_armor_after"], 7)?;
    require_i64(&report["expected_actuals"]["single_target_hp_after"], 220)?;
    require_i64(&report["expected_actuals"]["single_mana_after"], 65)?;
    require_i64(&report["expected_actuals"]["single_cooldown"], 3)?;
    require_i64(&report["expected_actuals"]["greater_magnitude"], 140)?;
    require_i64(
        &report["expected_actuals"]["greater_inherited_mana_cost"],
        35,
    )?;
    require_i64(&report["expected_actuals"]["autocast_casts"], 5)?;
    require_i64(&report["expected_actuals"]["autocast_mana_final"], 25)?;
    require_i64(&report["expected_actuals"]["autocast_target_hp_final"], 300)?;

    let readback = run.write_report(&report)?;
    println!(
        "ISSUE819_ABILITY_SYSTEM_FSV report={} sha256={} authored={} passive_armor={} single_hp={} autocast_casts={} autocast_mana={} edges={}",
        readback.path.display(),
        readback.sha256,
        persisted.sha256,
        armor_after,
        single_cast.target_hp_after,
        autocast.casts_landed,
        autocast.mana_final,
        readback.json["edges"]
            .as_array()
            .map(Vec::len)
            .unwrap_or_default(),
    );
    Ok(())
}

fn firebolt_bag() -> Bag {
    firebolt()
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
    let error = match AbilityData::lower(id, &props) {
        Ok(_) => return Err(format!("edge {case}: expected malformed ability to fail").into()),
        Err(error) => error,
    };
    Ok(json!({ "case": case, "error_code": error.code(), "error": error.to_string() }))
}

fn require_i64(value: &Value, expected: i64) -> Result<(), Box<dyn std::error::Error>> {
    match value.as_i64() {
        Some(actual) if actual == expected => Ok(()),
        actual => Err(format!("expected {expected}, got {actual:?}").into()),
    }
}
