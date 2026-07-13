//! #818 unit data editor - author -> persist -> readback -> in-sim behaviour FSV.
//!
//! Authors two WC3-style units as flat editor property bags (the exact key
//! format `litd-editor` `mcp_object_tools` persists), writes the authored
//! document to disk, reads it BACK, lowers the read-back bags through
//! `litd_engine::object_runtime::unit`, and simulates a deterministic melee duel
//! plus a movement advance. Every stat that decides the outcome is authored, so
//! the readback proves the runtime consumes the persisted data.

use std::collections::BTreeMap;

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    object_runtime::unit::{DuelOutcome, UnitData, simulate_advance, simulate_duel},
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

fn footman() -> Bag {
    bag(&[
        ("object.display_name", "Footman"),
        ("object.rawcode", "hfoo"),
        ("stats.hit_points", "420"),
        ("stats.mana", "0"),
        ("stats.armor", "2"),
        ("combat.damage", "12-14"),
        ("combat.attack_cooldown_ticks", "2"),
        ("movement.speed", "27"),
        ("art.model", "units/human/Footman/Footman.mdl"),
        ("sound.ready", "FootmanReady1"),
        ("techtree.requires", "hbar|none"),
    ])
}

fn grunt() -> Bag {
    bag(&[
        ("object.display_name", "Grunt"),
        ("object.rawcode", "ogru"),
        ("stats.hit_points", "700"),
        ("stats.armor", "1"),
        ("combat.damage", "19-25"),
        ("combat.attack_cooldown_ticks", "3"),
        ("movement.speed", "30"),
    ])
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue818_unit_data_runtime")?;

    // author -> persist.
    let authored: Doc = BTreeMap::from([
        ("unit.footman".to_string(), footman()),
        ("unit.grunt".to_string(), grunt()),
    ]);
    let document = json!({ "schema": "litd.editor.object_document.v1", "objects": authored });
    let persisted = run.write_json_artifact("authored-object-document.json", &document)?;

    // readback -> lower FROM the persisted bytes (not the in-memory originals).
    let read_objects: Doc = serde_json::from_value(persisted.json["objects"].clone())?;
    let footman = UnitData::lower("unit.footman", &read_objects["unit.footman"])?;
    let grunt = UnitData::lower("unit.grunt", &read_objects["unit.grunt"])?;

    // in-sim behaviour.
    let duel = simulate_duel(&footman, &grunt, 10_000);
    let advance = simulate_advance(&grunt, 100, 10);

    let report = json!({
        "schema": "litd.issue818.unit_data_runtime_fsv.v1",
        "issue": 818,
        "source_of_truth": {
            "authored_document": persisted.path.display().to_string(),
            "authored_sha256": persisted.sha256,
            "report_path": run.report_path().display().to_string(),
        },
        "lowered_units": { "footman": footman, "grunt": grunt },
        "expected_actuals": {
            "footman_hit_for": duel.left_hits_for,
            "grunt_hit_for": duel.right_hits_for,
            "ticks_elapsed": duel.ticks_elapsed,
            "footman_hp_final": duel.left_hp_final,
            "grunt_hp_final": duel.right_hp_final,
            "footman_attacks": duel.left_attacks_landed,
            "grunt_attacks": duel.right_attacks_landed,
            "advance_position": advance.position,
            "advance_arrival_tick": advance.arrived_at_tick,
        },
        "happy_path": { "duel": duel, "advance": advance },
        "edges": [
            edge("zero_cooldown", "unit.zero_cd", zero_cd())?,
            edge("non_positive_hit_points", "unit.dead_hp", dead_hp())?,
            edge("inverted_damage_range", "unit.bad_dmg", bad_dmg())?,
        ],
    });

    require_i64(&report["expected_actuals"]["footman_hit_for"], 12)?;
    require_i64(&report["expected_actuals"]["grunt_hit_for"], 20)?;
    require_i64(&report["expected_actuals"]["ticks_elapsed"], 63)?;
    require_i64(&report["expected_actuals"]["footman_hp_final"], 0)?;
    require_i64(&report["expected_actuals"]["grunt_hp_final"], 328)?;
    require_i64(&report["expected_actuals"]["footman_attacks"], 31)?;
    require_i64(&report["expected_actuals"]["grunt_attacks"], 21)?;
    require_i64(&report["expected_actuals"]["advance_position"], 100)?;
    require_i64(&report["expected_actuals"]["advance_arrival_tick"], 4)?;
    assert_eq!(duel.outcome, DuelOutcome::RightWins);

    let readback = run.write_report(&report)?;
    println!(
        "ISSUE818_UNIT_DATA_FSV report={} sha256={} authored={} outcome={:?} footman_hp={} grunt_hp={} ticks={} advance_pos={} edges={}",
        readback.path.display(),
        readback.sha256,
        persisted.sha256,
        duel.outcome,
        duel.left_hp_final,
        duel.right_hp_final,
        duel.ticks_elapsed,
        advance.position,
        readback.json["edges"]
            .as_array()
            .map(Vec::len)
            .unwrap_or_default(),
    );
    Ok(())
}

fn zero_cd() -> Bag {
    let mut props = footman();
    props.insert("combat.attack_cooldown_ticks".to_string(), "0".to_string());
    props
}

fn dead_hp() -> Bag {
    let mut props = footman();
    props.insert("stats.hit_points".to_string(), "0".to_string());
    props
}

fn bad_dmg() -> Bag {
    let mut props = footman();
    props.insert("combat.damage".to_string(), "20-10".to_string());
    props
}

fn edge(case: &str, id: &str, props: Bag) -> Result<Value, Box<dyn std::error::Error>> {
    let error = match UnitData::lower(id, &props) {
        Ok(_) => return Err(format!("edge {case}: expected malformed unit to fail").into()),
        Err(error) => error,
    };
    Ok(json!({
        "case": case,
        "error_code": error.code(),
        "error": error.to_string(),
    }))
}

fn require_i64(value: &Value, expected: i64) -> Result<(), Box<dyn std::error::Error>> {
    match value.as_i64() {
        Some(actual) if actual == expected => Ok(()),
        actual => Err(format!("expected {expected}, got {actual:?}").into()),
    }
}
