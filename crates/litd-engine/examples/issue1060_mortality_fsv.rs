use std::fs;

use litd_engine::{
    EngineError,
    fsv_artifacts::begin_issue_run,
    rpg::{
        AttributeScores, MortalityCharacterState, MortalityEvent, MortalityEventKind,
        MortalityPolicy, RPG_MORTALITY_SCHEMA, derive_mortality_stats, evaluate_mortality_aging,
        mortality_state_hash, record_mortality_event, validate_mortality_policy,
        validate_mortality_state,
    },
};
use litd_hash::sha256_hex;
use serde_json::{Value, json};

const WORLD_BIBLE_PATH: &str = "docs/lore/ashen-reach-world-bible.md";
const MOURNING_LORE_PATH: &str = "docs/lore/ashen-reach-peoples-mourning-legends.md";
const AGING_REF_PATH: &str = "docs/readme/S02-aging.png";
const MOURNING_REF_PATH: &str = "docs/readme/S15-mourning.png";
const CREATION_REF_PATH: &str = "docs/readme/12-character-creation.png";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue1060_mortality")?;
    let policy = MortalityPolicy::ashen_reach_defaults();
    let stats = derive_mortality_stats(16, &policy)?;
    let start = living_state(16);
    let first =
        record_mortality_event(&start, &policy, &combat_event("death.combat.ember_gate.1"))?;
    let second = record_mortality_event(
        &first.after_state,
        &policy,
        &combat_event("death.combat.ember_gate.2"),
    )?;
    let third = record_mortality_event(
        &second.after_state,
        &policy,
        &combat_event("death.combat.ember_gate.3"),
    )?;
    let mut final_state = living_state(4);
    final_state.total_deaths = 2;
    final_state.deaths_since_constitution_loss = 2;
    let final_death = record_mortality_event(
        &final_state,
        &policy,
        &combat_event("death.combat.last_fire").witnessed_by("npc.wall.witness"),
    )?;
    let mut old_human = living_state(16);
    old_human.age_years = 95;
    let mut old_elf = old_human.clone();
    old_elf.race_id = "race.ashen_elf".to_string();
    let human_aging = evaluate_mortality_aging(&old_human, &policy)?;
    let elf_aging = evaluate_mortality_aging(&old_elf, &policy)?;
    let old_age = record_mortality_event(
        &old_human,
        &policy,
        &MortalityEvent::new(
            "death.old_age.last_fire",
            MortalityEventKind::OldAge,
            "Kept the Last Fire until the hand could hold no torch.",
        ),
    )?;
    let edges = json!({
        "invalid_zero_deaths_per_loss": invalid_policy_edge(&policy),
        "unknown_race_rejected": unknown_race_edge(&policy),
        "living_con_threshold_rejected": live_threshold_edge(&policy),
        "death_after_permanent_death_rejected": dead_again_edge(&policy, &final_death.after_state),
        "early_old_age_death_rejected": early_old_age_edge(&policy),
    });
    require_all_edges_unchanged(&edges)?;

    let report = json!({
        "schema": "litd.issue1060.mortality_fsv.v1",
        "issue": 1060,
        "source_of_truth": {
            "report_path": run.report_path().display().to_string(),
            "latest_manifest_path": run.latest_manifest_path().display().to_string(),
            "sources": [
                source_readback(WORLD_BIBLE_PATH)?,
                source_readback(MOURNING_LORE_PATH)?,
                source_readback(AGING_REF_PATH)?,
                source_readback(MOURNING_REF_PATH)?,
                source_readback(CREATION_REF_PATH)?,
            ],
            "manual_gate": "Open this persisted JSON through Synapse/computer control, inspect the source hashes and readbacks, and confirm the screenshot/DOM readback is complete."
        },
        "sufficiency_argument": "The #1060 proof covers Constitution-derived durability, exact third-death permanent CON erosion, permanent death at CON 3 with a Mourning Wall handoff, race-dependent old-age death, and configurable server policy validation. Edge probes reject zero death-loss cadence, unknown race fallback, living CON-at-threshold state, death after permanent death, and early old-age death.",
        "expected_actuals": {
            "deaths_per_constitution_loss": 3,
            "permanent_death_constitution_threshold": 3,
            "constitution_16_hit_points": 128,
            "constitution_16_regen_per_tick": 32,
            "constitution_16_death_threshold": -44,
            "third_death_constitution_after": 15,
            "final_death_constitution_after": 3,
            "final_death_reason": "constitution_depleted",
            "mourning_wall_entry_id": "mourning.wall.char.aren_vael.3",
            "human_max_lifespan": 95,
            "elf_max_lifespan": 560,
            "old_age_death_reason": "old_age",
            "edge_count": 5,
            "edge_error_code": "LITD-RPG-STATS-INVALID-CONFIG"
        },
        "policy": {
            "server_policy_id": policy.server_policy_id,
            "source_issue": policy.source_issue,
            "deaths_per_constitution_loss": policy.deaths_per_constitution_loss,
            "permanent_death_constitution_threshold": policy.permanent_death_constitution_threshold,
            "mourning_wall_required": policy.mourning_wall_required,
        },
        "constitution_stats": stats,
        "death_erosion_sequence": {
            "start_state_sha256": mortality_state_hash(&start)?,
            "first": first,
            "second": second,
            "third": third,
        },
        "permanent_constitution_death": final_death,
        "aging": {
            "human": human_aging,
            "elf_same_age": elf_aging,
            "old_age_death": old_age,
        },
        "edges": edges
    });
    require_bool(
        &report["permanent_constitution_death"]["permanently_dead"],
        true,
    )?;
    require_str(
        &report["permanent_constitution_death"]["permanent_death_reason"],
        "constitution_depleted",
    )?;
    require_i64(
        &report["death_erosion_sequence"]["third"]["constitution_after"],
        15,
    )?;
    require_i64(
        &report["permanent_constitution_death"]["constitution_after"],
        3,
    )?;
    require_str(
        &report["aging"]["old_age_death"]["permanent_death_reason"],
        "old_age",
    )?;

    let readback = run.write_report(&report)?;
    println!(
        "ISSUE1060_MORTALITY_FSV report={} bytes={} sha256={} con16_hp={} con16_regen={} final_con={} old_age_reason={} edges={}",
        readback.path.display(),
        readback.bytes.len(),
        readback.sha256,
        readback.json["constitution_stats"]["constitution_hit_points"],
        readback.json["constitution_stats"]["regen_per_tick"],
        readback.json["permanent_constitution_death"]["constitution_after"],
        readback.json["aging"]["old_age_death"]["permanent_death_reason"],
        readback.json["edges"]
            .as_object()
            .map(|edges| edges.len())
            .unwrap_or_default(),
    );
    Ok(())
}

fn source_readback(path: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let bytes = fs::read(path)?;
    Ok(json!({
        "path": path,
        "bytes": bytes.len(),
        "sha256": sha256_hex(&bytes),
    }))
}

fn invalid_policy_edge(policy: &MortalityPolicy) -> Value {
    let mut invalid = policy.clone();
    invalid.deaths_per_constitution_loss = 0;
    edge_from_result(validate_mortality_policy(&invalid).map(|_| ()), true)
}

fn unknown_race_edge(policy: &MortalityPolicy) -> Value {
    let mut state = living_state(16);
    state.race_id = "race.missing".to_string();
    let before = mortality_state_hash(&state).unwrap();
    let result = validate_mortality_state(&state, policy).map(|_| ());
    let after = mortality_state_hash(&state).unwrap();
    edge_from_result(result, before == after)
}

fn live_threshold_edge(policy: &MortalityPolicy) -> Value {
    let state = living_state(3);
    let before = mortality_state_hash(&state).unwrap();
    let result = validate_mortality_state(&state, policy).map(|_| ());
    let after = mortality_state_hash(&state).unwrap();
    edge_from_result(result, before == after)
}

fn dead_again_edge(policy: &MortalityPolicy, state: &MortalityCharacterState) -> Value {
    let before = mortality_state_hash(state).unwrap();
    let result = record_mortality_event(state, policy, &combat_event("death.combat.after_final"))
        .map(|_| ());
    let after = mortality_state_hash(state).unwrap();
    edge_from_result(result, before == after)
}

fn early_old_age_edge(policy: &MortalityPolicy) -> Value {
    let state = living_state(16);
    let before = mortality_state_hash(&state).unwrap();
    let result = record_mortality_event(
        &state,
        policy,
        &MortalityEvent::new(
            "death.old_age.too_early",
            MortalityEventKind::OldAge,
            "This should not bypass the race lifespan.",
        ),
    )
    .map(|_| ());
    let after = mortality_state_hash(&state).unwrap();
    edge_from_result(result, before == after)
}

fn edge_from_result(result: Result<(), EngineError>, state_unchanged: bool) -> Value {
    match result {
        Ok(()) => json!({
            "unexpected_success": true,
            "state_unchanged": state_unchanged,
        }),
        Err(error) => json!({
            "error_code": error.code(),
            "error": error.to_string(),
            "state_unchanged": state_unchanged,
        }),
    }
}

fn living_state(current_constitution: i16) -> MortalityCharacterState {
    MortalityCharacterState {
        schema: RPG_MORTALITY_SCHEMA.to_string(),
        character_id: "char.aren_vael".to_string(),
        character_name: "Aren Vael".to_string(),
        race_id: "race.ashen_human".to_string(),
        level: 12,
        age_years: 44,
        base_attributes: AttributeScores::new(14, 11, 12, 13, 16, 10),
        current_constitution,
        deaths_since_constitution_loss: 0,
        total_deaths: 0,
        permanently_dead: false,
        mourning_wall_entry_id: None,
    }
}

fn combat_event(event_id: &str) -> MortalityEvent {
    MortalityEvent::new(
        event_id,
        MortalityEventKind::CombatDeath,
        "Held the Ember Gate while the caravan crossed.",
    )
}

fn require_bool(value: &Value, expected: bool) -> Result<(), EngineError> {
    if value.as_bool() != Some(expected) {
        return Err(EngineError::RpgStatsInvalidConfig {
            field: "issue1060.report.bool".to_string(),
            reason: format!("expected {expected}, got {value}"),
        });
    }
    Ok(())
}

fn require_str(value: &Value, expected: &str) -> Result<(), EngineError> {
    if value.as_str() != Some(expected) {
        return Err(EngineError::RpgStatsInvalidConfig {
            field: "issue1060.report.str".to_string(),
            reason: format!("expected {expected}, got {value}"),
        });
    }
    Ok(())
}

fn require_i64(value: &Value, expected: i64) -> Result<(), EngineError> {
    if value.as_i64() != Some(expected) {
        return Err(EngineError::RpgStatsInvalidConfig {
            field: "issue1060.report.i64".to_string(),
            reason: format!("expected {expected}, got {value}"),
        });
    }
    Ok(())
}

fn require_all_edges_unchanged(edges: &Value) -> Result<(), EngineError> {
    for (name, edge) in edges.as_object().into_iter().flatten() {
        if edge["state_unchanged"] != true {
            return Err(EngineError::RpgStatsInvalidConfig {
                field: format!("issue1060.edge.{name}"),
                reason: "edge mutated source state".to_string(),
            });
        }
        if edge["error_code"] != "LITD-RPG-STATS-INVALID-CONFIG" {
            return Err(EngineError::RpgStatsInvalidConfig {
                field: format!("issue1060.edge.{name}"),
                reason: format!("expected RPG stats error, got {edge}"),
            });
        }
    }
    Ok(())
}
