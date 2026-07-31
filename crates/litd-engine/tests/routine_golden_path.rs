//! Minimal production-library smoke tests for the fast edit loop.
//!
//! These intentionally exercise the deterministic runtime and min-spec settings
//! through the public library surface. The exhaustive unit/FSV suites remain in
//! their existing gates; this target exists so a routine edit does not compile
//! the entire lib's cfg(test) module graph just to run one filtered test.

use litd_engine::{
    editor_min_spec::{AdapterClass, EditorDegradeSettings},
    game_runtime::{CampaignKvStore, GameRuntime, TimeOfDayConfig, TimeOfDayState},
    sim::SimConfig,
};

#[test]
fn deterministic_runtime_replays_the_golden_path() {
    let config = SimConfig::new(20).expect("golden tick config");
    let time = TimeOfDayState::new(
        TimeOfDayConfig {
            day_length_ticks: 100,
            base_sight_radius_mm: 10_000,
            night_sight_penalty_permille: 250,
        },
        0,
        0,
    )
    .expect("golden time-of-day config");
    let store = CampaignKvStore::new("routine-golden", 0).expect("golden campaign store");
    let mut first =
        GameRuntime::<8, 16>::new(config, 42, time.clone(), store.clone()).expect("first runtime");
    let mut second = GameRuntime::<8, 16>::new(config, 42, time, store).expect("second runtime");

    assert_eq!(
        first.run_ticks(3).expect("first replay"),
        second.run_ticks(3).expect("second replay")
    );
    assert_eq!(first.combined_state_hash(), second.combined_state_hash());
}

#[test]
fn min_spec_defaults_validate_without_silent_clamping() {
    let settings = EditorDegradeSettings::defaults_for(AdapterClass::Unknown);
    assert_eq!(settings.shadow_atlas_size, 1024);
    assert_eq!(settings.viewport_resolution_scale_percent, 75);
    settings.validate().expect("default min-spec settings");
}
