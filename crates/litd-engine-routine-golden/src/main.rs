//! Production-profile deterministic engine golden path.
//!
//! This is an executable rather than a Cargo test target so the routine gate can execute the
//! real public engine path without building a second cfg(test) artifact. Any mismatch exits
//! non-zero with the failing source-of-truth values.

use std::error::Error;

use litd_engine::{
    editor_min_spec::{AdapterClass, EditorDegradeSettings},
    game_runtime::{
        AuthoredUnit, CampaignKvStore, EconomyRulesetAuthor, GameRuntime, LoweredResourceKind,
        LoweredResourceNode, LoweredUpkeepTier, MatchBlueprint, MatchRuntimeSession,
        RuntimeDatasetsManifest, SessionOrder, TimeOfDayConfig, TimeOfDayState,
        datasets::lower_runtime_constants,
        players::{PlayerController, PlayerSlot},
        trigger_graph::{LoweredTrigger, TriggerAction, TriggerEvent, lower_trigger_graph},
        victory::VictoryCondition,
    },
    sim::SimConfig,
};

const TICK_RATE: u32 = 4;
const WORKER: u32 = 77;
const NODE: &str = "gold_mine";

fn issue804_manifest() -> Result<RuntimeDatasetsManifest, Box<dyn Error>> {
    let economy = EconomyRulesetAuthor::new(TICK_RATE, 8, 1)
        .resource(LoweredResourceKind {
            key: "gold".to_string(),
            display_name: "Gold".to_string(),
            starting_balance: 1_000,
        })
        .upkeep_tier(LoweredUpkeepTier {
            name: "standard".to_string(),
            food_min: 0,
            food_max: 0,
            income_numerator: 1,
            income_denominator: 1,
        })
        .node(LoweredResourceNode {
            node_id: NODE.to_string(),
            resource_key: "gold".to_string(),
            cell_x: 1,
            cell_z: 0,
            amount_total: 100,
            yield_per_trip: 10,
        })
        .lower()?;
    let slots = vec![
        PlayerSlot {
            id: 0,
            controller: PlayerController::Human,
            force: 0,
            color: 0,
            handicap_pct: 100,
        },
        PlayerSlot {
            id: 1,
            controller: PlayerController::Computer,
            force: 1,
            color: 1,
            handicap_pct: 100,
        },
    ];
    let mut blueprint = MatchBlueprint::new("issue804_golden", slots, 2);
    blueprint.author_condition(VictoryCondition::AllEnemyStructuresDestroyed);
    blueprint.author_unit(AuthoredUnit {
        unit: 1,
        owner: 0,
        is_structure: true,
        capabilities: Vec::new(),
    });
    blueprint.author_unit(AuthoredUnit {
        unit: 2,
        owner: 1,
        is_structure: true,
        capabilities: Vec::new(),
    });
    let lowered_match = blueprint.lower()?;
    let constants = lower_runtime_constants(TICK_RATE, 200, 6_000, 500, 1_000, 16, 16, 0x804)?;
    let triggers = lower_trigger_graph(
        Vec::new(),
        vec![LoweredTrigger {
            trigger_id: "gold_reward".to_string(),
            enabled: true,
            initially_on: true,
            events: vec![TriggerEvent::MapInitialization],
            conditions: Vec::new(),
            actions: vec![
                TriggerAction::GrantResource {
                    key: "gold".to_string(),
                    amount: 250,
                },
                TriggerAction::SpendResource {
                    key: "gold".to_string(),
                    amount: 100,
                },
            ],
        }],
    )?;
    Ok(RuntimeDatasetsManifest::assemble_with_triggers(
        economy,
        lowered_match,
        constants,
        Vec::new(),
        Some(triggers),
    )?)
}

fn run_issue804_golden() -> Result<u64, Box<dyn Error>> {
    let manifest = issue804_manifest()?;
    let mut session = MatchRuntimeSession::from_manifest(&manifest)?;
    session.apply(SessionOrder::Tick)?;
    if session.economy().accounts().balance("gold") != 1_150 {
        return Err("authored grant/spend did not produce exact gold balance".into());
    }
    session.apply(SessionOrder::AddWorker {
        worker_id: WORKER,
        node_id: NODE.to_string(),
    })?;
    session.apply(SessionOrder::Tick)?;
    session.apply(SessionOrder::Tick)?;
    let worker = session.economy().worker(WORKER).ok_or("worker missing")?;
    if worker.carried != 10 || worker.deposit_cooldown != 1 {
        return Err(format!("worker did not reach deposit boundary: {worker:?}").into());
    }
    session.apply(SessionOrder::Tick)?;
    if session.economy().accounts().balance("gold") != 1_160
        || session.economy().node_remaining(NODE) != 90
    {
        return Err("harvest deposit did not commit exact resource and node state".into());
    }
    Ok(session.combined_state_hash())
}

fn main() -> Result<(), Box<dyn Error>> {
    let config = SimConfig::new(20)?;
    let time = TimeOfDayState::new(
        TimeOfDayConfig {
            day_length_ticks: 100,
            base_sight_radius_mm: 10_000,
            night_sight_penalty_permille: 250,
        },
        0,
        0,
    )?;
    let store = CampaignKvStore::new("routine-golden", 0)?;
    let mut first = GameRuntime::<8, 16>::new(config, 42, time.clone(), store.clone())?;
    let mut second = GameRuntime::<8, 16>::new(config, 42, time, store)?;
    let first_result = first.run_ticks(3)?;
    let second_result = second.run_ticks(3)?;
    if first_result != second_result {
        return Err(format!(
            "deterministic replay mismatch: first={first_result:?} second={second_result:?}"
        )
        .into());
    }
    let first_hash = first.combined_state_hash();
    let second_hash = second.combined_state_hash();
    if first_hash != second_hash {
        return Err(format!(
            "deterministic state hash mismatch: first={first_hash:#x} second={second_hash:#x}"
        )
        .into());
    }

    let issue804_hash = run_issue804_golden()?;

    let settings = EditorDegradeSettings::defaults_for(AdapterClass::Unknown);
    settings.validate()?;
    if settings.shadow_atlas_size != 1024 || settings.viewport_resolution_scale_percent != 75 {
        return Err(format!(
            "min-spec defaults changed: shadow_atlas_size={} viewport_scale={}",
            settings.shadow_atlas_size, settings.viewport_resolution_scale_percent
        )
        .into());
    }

    println!(
        "ENGINE_GOLDEN_PASS replay_ticks=3 state_hash={first_hash:#x} issue804_state_hash={issue804_hash:#x} shadow_atlas_size={} viewport_scale={} ",
        settings.shadow_atlas_size, settings.viewport_resolution_scale_percent
    );
    Ok(())
}
