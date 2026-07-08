use std::fs;

use litd_engine::{
    EngineError,
    fsv_artifacts::begin_issue_run,
    rpg::{
        AttributeScores, InfernalAttritionPolicy, InfernalAttritionState, InfernalAttritionStep,
        InfernalCircleId, MortalityCharacterState, MortalityPolicy, RPG_INFERNAL_ATTRITION_SCHEMA,
        RPG_MORTALITY_SCHEMA, apply_infernal_attrition, infernal_attrition_state_hash,
        validate_infernal_attrition_policy, validate_infernal_attrition_state,
        validate_infernal_attrition_step,
    },
};
use litd_hash::sha256_hex;
use serde_json::{Value, json};

const WORLD_BIBLE_PATH: &str = "docs/lore/ashen-reach-world-bible.md";
const COSMOLOGY_PATH: &str = "docs/lore/ashen-reach-cosmology.md";
const GAZETTEER_PATH: &str = "docs/lore/ashen-reach-ages-gazetteer.md";
const INFERNAL_REF_PATH: &str = "docs/readme/S06-infernal-deeps.png";
const GAMEPLAY_REF_PATH: &str = "docs/readme/GP14-infernal.png";
const EMBER_REF_PATH: &str = "docs/readme/H03-ember-wastes.png";
const DARK_REF_PATH: &str = "docs/readme/H05-hungering-dark.png";
const TOMBS_REF_PATH: &str = "docs/readme/H06-bone-choir.png";
const RELIC_REF_PATH: &str = "docs/readme/H08-relic-vault.png";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue1070_infernal_attrition")?;
    let mortality = MortalityPolicy::ashen_reach_defaults();
    let attrition = InfernalAttritionPolicy::ashen_reach_defaults();
    validate_infernal_attrition_policy(&attrition)?;

    let ember = apply_infernal_attrition(
        &state(InfernalCircleId::EmberWastes, 220, 16, 0),
        &attrition,
        &mortality,
        &step("ember.heat.5", InfernalCircleId::EmberWastes, 5, 0),
    )?;
    let dark = apply_infernal_attrition(
        &state(InfernalCircleId::HungeringDark, 100, 16, 0),
        &attrition,
        &mortality,
        &step("dark.pressure.10", InfernalCircleId::HungeringDark, 10, 50),
    )?;
    let soul = apply_infernal_attrition(
        &state(InfernalCircleId::WailingTombs, 120, 16, 90),
        &attrition,
        &mortality,
        &step("tombs.soul.1", InfernalCircleId::WailingTombs, 1, 0),
    )?;
    let hp_threshold = apply_infernal_attrition(
        &state(InfernalCircleId::EmberWastes, 0, 16, 0),
        &attrition,
        &mortality,
        &step("ember.hp.threshold", InfernalCircleId::EmberWastes, 5, 0),
    )?;
    let direct_con_death = apply_infernal_attrition(
        &state(InfernalCircleId::WailingTombs, 120, 4, 90),
        &attrition,
        &mortality,
        &step("tombs.soul.final", InfernalCircleId::WailingTombs, 1, 0),
    )?;
    let mortality_handoff = apply_infernal_attrition(
        &state_with_deaths(InfernalCircleId::EmberWastes, 0, 4, 0, 2, 8),
        &attrition,
        &mortality,
        &step("ember.hp.third_death", InfernalCircleId::EmberWastes, 5, 0),
    )?;

    let edges = json!({
        "duplicate_circle_rejected": duplicate_circle_edge(&attrition),
        "missing_circle_rejected": missing_circle_edge(&attrition),
        "zero_tick_rejected": zero_tick_edge(&attrition),
        "over_mitigation_rejected": over_mitigation_edge(&attrition),
        "over_max_tick_rejected": over_max_tick_edge(&attrition),
        "state_strain_boundary_rejected": state_strain_edge(&attrition, &mortality),
        "circle_mismatch_rejected": circle_mismatch_edge(&attrition, &mortality),
    });
    require_all_edges_unchanged(&edges)?;

    let report = json!({
        "schema": "litd.issue1070.infernal_attrition_fsv.v1",
        "issue": 1070,
        "source_of_truth": {
            "report_path": run.report_path().display().to_string(),
            "latest_manifest_path": run.latest_manifest_path().display().to_string(),
            "sources": [
                source_readback(WORLD_BIBLE_PATH)?,
                source_readback(COSMOLOGY_PATH)?,
                source_readback(GAZETTEER_PATH)?,
                source_readback(INFERNAL_REF_PATH)?,
                source_readback(GAMEPLAY_REF_PATH)?,
                source_readback(EMBER_REF_PATH)?,
                source_readback(DARK_REF_PATH)?,
                source_readback(TOMBS_REF_PATH)?,
                source_readback(RELIC_REF_PATH)?,
            ],
            "manual_gate": "Open this persisted JSON through Synapse/computer control, inspect the source hashes and expected actuals, and separately inspect a saved bitmap from the same browser target."
        },
        "sufficiency_argument": "The #1070 proof fixes a seven-circle Infernal Deeps attrition policy and exercises the required environmental lanes: Ember Wastes heat drains health and Constitution strain over time, Hungering Dark pressure honors bounded mitigation without a fallback, Wailing Tombs soul-drain converts accumulated strain into direct Constitution loss, health-threshold collapse records a HollowAttrition mortality event, direct Constitution drain at CON 3 creates a #1070 Mourning Wall handoff, and a same-system HP death can forward mortality's own permanent-death handoff. Seven edge probes prove invalid policy, step, state, and circle-mismatch inputs fail closed without mutating source state.",
        "expected_actuals": {
            "circle_count": 7,
            "source_issue": 1070,
            "constitution_strain_per_loss": 100,
            "max_step_ticks": 240,
            "max_mitigation_percent": 80,
            "ember_heat_health_after": 175,
            "ember_heat_strain_after": 60,
            "dark_pressure_health_after": 65,
            "dark_pressure_strain_gained": 75,
            "soul_drain_constitution_lost": 1,
            "soul_drain_constitution_after": 15,
            "hp_threshold_event_kind": "hollow_attrition",
            "hp_threshold_death_reason": "infernal_death_threshold",
            "direct_con_death_reason": "infernal_constitution_drained",
            "direct_con_death_source_issue": 1070,
            "mortality_handoff_reason": "constitution_depleted",
            "mortality_handoff_source_issue": 1060,
            "edge_count": 7,
            "edge_error_code": "LITD-RPG-STATS-INVALID-CONFIG"
        },
        "policy": {
            "server_policy_id": attrition.server_policy_id,
            "source_issue": attrition.source_issue,
            "constitution_strain_per_loss": attrition.constitution_strain_per_loss,
            "max_step_ticks": attrition.max_step_ticks,
            "max_mitigation_percent": attrition.max_mitigation_percent,
            "circles": attrition.circles,
        },
        "happy_path": {
            "ember_heat": ember,
            "hungering_dark_pressure": dark,
            "wailing_tombs_soul_drain": soul,
            "hp_threshold_mortality": hp_threshold,
            "direct_constitution_death": direct_con_death,
            "mortality_handoff": mortality_handoff,
        },
        "edges": edges
    });
    require_i64(&report["happy_path"]["ember_heat"]["health_after"], 175)?;
    require_i64(
        &report["happy_path"]["hungering_dark_pressure"]["strain_gained"],
        75,
    )?;
    require_i64(
        &report["happy_path"]["wailing_tombs_soul_drain"]["constitution_lost_to_strain"],
        1,
    )?;
    require_str(
        &report["happy_path"]["hp_threshold_mortality"]["death"]["reason"],
        "infernal_death_threshold",
    )?;
    require_str(
        &report["happy_path"]["direct_constitution_death"]["death"]["reason"],
        "infernal_constitution_drained",
    )?;
    require_i64(
        &report["happy_path"]["direct_constitution_death"]["death"]["mourning_wall_entry"]["source_issue"],
        1070,
    )?;
    require_str(
        &report["happy_path"]["mortality_handoff"]["death"]["reason"],
        "constitution_depleted",
    )?;
    require_i64(
        &report["happy_path"]["mortality_handoff"]["death"]["mourning_wall_entry"]["source_issue"],
        1060,
    )?;

    let readback = run.write_report(&report)?;
    println!(
        "ISSUE1070_INFERNAL_ATTRITION_FSV report={} bytes={} sha256={} ember_hp={} dark_strain={} soul_con={} direct_death_reason={} handoff_reason={} edges={}",
        readback.path.display(),
        readback.bytes.len(),
        readback.sha256,
        readback.json["happy_path"]["ember_heat"]["health_after"],
        readback.json["happy_path"]["hungering_dark_pressure"]["strain_gained"],
        readback.json["happy_path"]["wailing_tombs_soul_drain"]["constitution_after"],
        readback.json["happy_path"]["direct_constitution_death"]["death"]["reason"],
        readback.json["happy_path"]["mortality_handoff"]["death"]["reason"],
        readback.json["edges"]
            .as_object()
            .map(|edges| edges.len())
            .unwrap_or_default(),
    );
    Ok(())
}

fn source_readback(path: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let bytes = fs::read(path)?;
    Ok(json!({"path": path, "bytes": bytes.len(), "sha256": sha256_hex(&bytes)}))
}

fn duplicate_circle_edge(policy: &InfernalAttritionPolicy) -> Value {
    let mut invalid = policy.clone();
    invalid.circles[1].circle_id = InfernalCircleId::Threshold;
    edge_from_result(validate_infernal_attrition_policy(&invalid), true)
}

fn missing_circle_edge(policy: &InfernalAttritionPolicy) -> Value {
    let mut invalid = policy.clone();
    invalid.circles.pop();
    edge_from_result(validate_infernal_attrition_policy(&invalid), true)
}

fn zero_tick_edge(policy: &InfernalAttritionPolicy) -> Value {
    edge_from_result(
        validate_infernal_attrition_step(
            &step("edge.zero", InfernalCircleId::EmberWastes, 0, 0),
            policy,
        ),
        true,
    )
}

fn over_mitigation_edge(policy: &InfernalAttritionPolicy) -> Value {
    edge_from_result(
        validate_infernal_attrition_step(
            &step("edge.mitigation", InfernalCircleId::EmberWastes, 1, 90),
            policy,
        ),
        true,
    )
}

fn over_max_tick_edge(policy: &InfernalAttritionPolicy) -> Value {
    edge_from_result(
        validate_infernal_attrition_step(
            &step("edge.max_tick", InfernalCircleId::EmberWastes, 241, 0),
            policy,
        ),
        true,
    )
}

fn state_strain_edge(attrition: &InfernalAttritionPolicy, mortality: &MortalityPolicy) -> Value {
    let state = state(InfernalCircleId::EmberWastes, 100, 16, 100);
    let before = infernal_attrition_state_hash(&state).unwrap();
    let result = validate_infernal_attrition_state(&state, attrition, mortality);
    let after = infernal_attrition_state_hash(&state).unwrap();
    edge_from_result(result, before == after)
}

fn circle_mismatch_edge(attrition: &InfernalAttritionPolicy, mortality: &MortalityPolicy) -> Value {
    let state = state(InfernalCircleId::EmberWastes, 100, 16, 0);
    let before = infernal_attrition_state_hash(&state).unwrap();
    let result = apply_infernal_attrition(
        &state,
        attrition,
        mortality,
        &step("edge.circle", InfernalCircleId::WailingTombs, 1, 0),
    )
    .map(|_| ());
    let after = infernal_attrition_state_hash(&state).unwrap();
    edge_from_result(result, before == after)
}

fn edge_from_result<T>(result: Result<T, EngineError>, state_unchanged: bool) -> Value {
    match result {
        Ok(_) => json!({"unexpected_success": true, "state_unchanged": state_unchanged}),
        Err(error) => json!({
            "error_code": error.code(),
            "error": error.to_string(),
            "state_unchanged": state_unchanged,
        }),
    }
}

fn state(
    circle_id: InfernalCircleId,
    hit_points: i32,
    current_constitution: i16,
    constitution_strain: i32,
) -> InfernalAttritionState {
    state_with_deaths(
        circle_id,
        hit_points,
        current_constitution,
        constitution_strain,
        0,
        0,
    )
}

fn state_with_deaths(
    circle_id: InfernalCircleId,
    hit_points: i32,
    current_constitution: i16,
    constitution_strain: i32,
    deaths_since_constitution_loss: u16,
    total_deaths: u32,
) -> InfernalAttritionState {
    InfernalAttritionState {
        schema: RPG_INFERNAL_ATTRITION_SCHEMA.to_string(),
        run_id: "run.infernal.deeps.1070".to_string(),
        party_member_id: "party.vanguard".to_string(),
        circle_id,
        hit_points,
        max_hit_points: 220,
        constitution_strain,
        total_exposure_ticks: 0,
        mortality_state: mortality_state(
            current_constitution,
            deaths_since_constitution_loss,
            total_deaths,
        ),
    }
}

fn mortality_state(
    current_constitution: i16,
    deaths_since_constitution_loss: u16,
    total_deaths: u32,
) -> MortalityCharacterState {
    MortalityCharacterState {
        schema: RPG_MORTALITY_SCHEMA.to_string(),
        character_id: "char.hellrunner".to_string(),
        character_name: "Ira Cindermark".to_string(),
        race_id: "race.ashen_human".to_string(),
        level: 51,
        age_years: 39,
        base_attributes: AttributeScores::new(16, 13, 12, 14, 16, 11),
        current_constitution,
        deaths_since_constitution_loss,
        total_deaths,
        permanently_dead: false,
        mourning_wall_entry_id: None,
    }
}

fn step(
    step_id: &str,
    circle_id: InfernalCircleId,
    tick_count: u16,
    mitigation_percent: u8,
) -> InfernalAttritionStep {
    InfernalAttritionStep {
        step_id: step_id.to_string(),
        circle_id,
        tick_count,
        mitigation_percent,
    }
}

fn require_str(value: &Value, expected: &str) -> Result<(), EngineError> {
    if value.as_str() != Some(expected) {
        return Err(EngineError::RpgStatsInvalidConfig {
            field: "issue1070.report.str".to_string(),
            reason: format!("expected {expected}, got {value}"),
        });
    }
    Ok(())
}

fn require_i64(value: &Value, expected: i64) -> Result<(), EngineError> {
    if value.as_i64() != Some(expected) {
        return Err(EngineError::RpgStatsInvalidConfig {
            field: "issue1070.report.i64".to_string(),
            reason: format!("expected {expected}, got {value}"),
        });
    }
    Ok(())
}

fn require_all_edges_unchanged(edges: &Value) -> Result<(), EngineError> {
    for (name, edge) in edges.as_object().into_iter().flatten() {
        if edge["state_unchanged"] != true {
            return Err(EngineError::RpgStatsInvalidConfig {
                field: format!("issue1070.edge.{name}"),
                reason: "edge mutated source state".to_string(),
            });
        }
        if edge["error_code"] != "LITD-RPG-STATS-INVALID-CONFIG" {
            return Err(EngineError::RpgStatsInvalidConfig {
                field: format!("issue1070.edge.{name}"),
                reason: format!("expected RPG stats error, got {edge}"),
            });
        }
    }
    Ok(())
}
