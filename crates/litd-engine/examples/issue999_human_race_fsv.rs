use litd_engine::{
    EngineError,
    fsv_artifacts::begin_issue_run,
    rpg::{
        ASHEN_HUMAN_RACE_ID, AttributeBuildInput, AttributeScores, DerivedStatFormulaTable,
        RaceResistanceProfile, derive_character_stats, human_race_attribute_caps, human_race_spec,
        race_spec_readback, validate_race_spec,
    },
};
use serde_json::{Value, json};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue999_human_race_spec")?;
    let spec = human_race_spec();
    let readback = race_spec_readback(&spec)?;
    let stats_probe = attribute_pipeline_probe()?;
    let edges = vec![
        edge("wrong_schema", wrong_schema())?,
        edge("stale_renderer", stale_renderer())?,
        edge("invalid_vision", invalid_vision())?,
        edge("duplicate_resistance", duplicate_resistance())?,
        edge("missing_hometown", missing_hometown())?,
    ];
    let report = json!({
        "schema": "litd.issue999.human_race_fsv.v1",
        "issue": 999,
        "source_of_truth": {
            "report_path": run.report_path().display().to_string(),
            "latest_manifest_path": run.latest_manifest_path().display().to_string(),
            "mechanics_source_url": "https://wiki.carrionfields.net/race/human",
            "canon_docs": [
                "docs/lore/ashen-reach-world-bible.md",
                "docs/lore/ashen-reach-peoples-mourning-legends.md"
            ],
            "manual_gate": "Open this report through Synapse and inspect happy_path, stats_probe, and edges against expected_actuals."
        },
        "sufficiency_argument": "The #999 slice is the Human race data row. A single exact row is sufficient because #999 does not require the other #985 race rows. The happy path proves Human source mechanics and Ashen Reach canon fields are persisted in code; the stats probe proves the row feeds the existing attribute pipeline; edge probes prove stale renderer, bad schema, invalid vision, duplicate resistance, and missing hometown fail closed.",
        "expected_actuals": {
            "race_id": ASHEN_HUMAN_RACE_ID,
            "source_issue": 999,
            "stat_caps": {"strength": 20, "intelligence": 20, "wisdom": 20, "dexterity": 20, "constitution": 20, "charisma": 20},
            "alignment": "any",
            "ethos": "any",
            "size": "medium",
            "resistance_count": 0,
            "vulnerability_count": 0,
            "innate_ability_count": 0,
            "infravision": false,
            "class_access": "all",
            "experience_penalty_percent": 0,
            "hometown_count": 3,
            "visual_renderer": "Rust/wgpu",
            "animation_count": 8,
            "edge_count": 5,
            "error_code": "LITD-RPG-STATS-INVALID-CONFIG"
        },
        "happy_path": readback,
        "stats_probe": stats_probe,
        "edges": edges,
    });
    let readback = run.write_report(&report)?;
    println!(
        "ISSUE999_HUMAN_RACE_FSV report={} bytes={} sha256={} race={} caps={} xp={} edges={}",
        readback.path.display(),
        readback.bytes.len(),
        readback.sha256,
        readback.json["happy_path"]["race_id"],
        readback.json["happy_path"]["stat_caps"],
        readback.json["happy_path"]["experience_penalty_percent"],
        readback.json["edges"]
            .as_array()
            .map(Vec::len)
            .unwrap_or_default(),
    );
    Ok(())
}

fn attribute_pipeline_probe() -> Result<Value, EngineError> {
    let table = DerivedStatFormulaTable::mud_defaults();
    let input = AttributeBuildInput {
        character_id: "char.galdmere.wayfarer".to_string(),
        race_id: ASHEN_HUMAN_RACE_ID.to_string(),
        level: 5,
        base: AttributeScores::new(20, 20, 20, 20, 20, 20),
        race_caps: vec![human_race_attribute_caps()],
        modifiers: Vec::new(),
    };
    let readback = derive_character_stats(&input, &table)?;
    Ok(json!({
        "race_id": readback.race_id,
        "race_caps": readback.race_caps,
        "effective_attributes": readback.effective_attributes,
        "cap_clamps": readback.cap_clamps,
        "result_sha256": readback.result_sha256,
    }))
}

fn edge(case: &str, spec: litd_engine::rpg::RaceSpec) -> Result<Value, EngineError> {
    let before = spec_hash(&spec)?;
    let error = match validate_race_spec(&spec) {
        Ok(_) => {
            return Err(EngineError::RpgStatsInvalidConfig {
                field: format!("edge.{case}"),
                reason: "expected invalid race spec to fail".to_string(),
            });
        }
        Err(error) => error,
    };
    let after = spec_hash(&spec)?;
    Ok(json!({
        "case": case,
        "before_spec_sha256": before,
        "after_spec_sha256": after,
        "state_unchanged": before == after,
        "error_code": error.code(),
        "error": error.to_string(),
    }))
}

fn wrong_schema() -> litd_engine::rpg::RaceSpec {
    let mut spec = human_race_spec();
    spec.schema = "litd.rpg.race_spec.bad".to_string();
    spec
}

fn stale_renderer() -> litd_engine::rpg::RaceSpec {
    let mut spec = human_race_spec();
    spec.visual.renderer = "g3n-native".to_string();
    spec
}

fn invalid_vision() -> litd_engine::rpg::RaceSpec {
    let mut spec = human_race_spec();
    spec.vision.infravision_tiles = 6;
    spec
}

fn duplicate_resistance() -> litd_engine::rpg::RaceSpec {
    let mut spec = human_race_spec();
    spec.resistances = vec![
        RaceResistanceProfile {
            resistance_id: "fire".to_string(),
            amount: 5,
        },
        RaceResistanceProfile {
            resistance_id: "fire".to_string(),
            amount: 7,
        },
    ];
    spec
}

fn missing_hometown() -> litd_engine::rpg::RaceSpec {
    let mut spec = human_race_spec();
    spec.hometowns.clear();
    spec
}

fn spec_hash(spec: &litd_engine::rpg::RaceSpec) -> Result<String, EngineError> {
    serde_json::to_vec(spec)
        .map(|bytes| litd_hash::sha256_hex(&bytes))
        .map_err(|error| EngineError::SerializationFailed {
            format: "json",
            reason: format!("serialize race spec edge: {error}"),
        })
}
