//! Production-profile deterministic engine golden path.
//!
//! This is an executable rather than a Cargo test target so the routine gate can execute the
//! real public engine path without building a second cfg(test) artifact. Any mismatch exits
//! non-zero with the failing source-of-truth values.

use std::error::Error;

use litd_engine::{
    editor_min_spec::{AdapterClass, EditorDegradeSettings},
    game_runtime::{CampaignKvStore, GameRuntime, TimeOfDayConfig, TimeOfDayState},
    sim::SimConfig,
};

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
        "ENGINE_GOLDEN_PASS replay_ticks=3 state_hash={first_hash:#x} shadow_atlas_size={} viewport_scale={} ",
        settings.shadow_atlas_size, settings.viewport_resolution_scale_percent
    );
    Ok(())
}
