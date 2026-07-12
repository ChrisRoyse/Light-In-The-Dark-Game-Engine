//! Full-State-Verification harness for WC3-parity day/night + weather (#848).
//!
//! Drives a real environment (day/night clock advanced across a day boundary, weather
//! effects toggled and scaled), reads it back FROM DISK, and proves the persisted
//! fingerprint matches. Every acceptance boolean gates the exit (#800 sec 2).
//!
//! Minimal-sufficient dataset (#800 sec 1): a 480-tick day (dawn 120 / dusk 360) advanced
//! from mid-day across the midnight boundary (proves wrap + day-count + night flip) plus
//! two weather effects (proves toggle/intensity/active projection); three edge cases
//! cover the zero-length day, bad dawn/dusk ordering, and an unknown weather id.

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    wc3_environment::{DayNightCycle, Environment, WeatherKind},
};
use serde_json::json;

fn ensure(condition: bool, message: &str) -> Result<(), Box<dyn std::error::Error>> {
    if condition {
        Ok(())
    } else {
        Err(format!("ISSUE848 acceptance failed: {message}").into())
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue848_wc3_environment")?;

    let cycle = DayNightCycle::new(480, 120, 360, 240)?; // start mid-day
    let mut env = Environment::new(cycle);
    let day_at_start = env.day_night.is_day();
    // Advance 240 ticks -> crosses midnight into a new day at tick 0 (night).
    let days_crossed = env.day_night.advance(240);
    let night_after = env.day_night.is_night();
    let phase = env.day_night.phase_permille();

    env.weather
        .add_effect("storm", WeatherKind::Rain, "north", 40)?;
    env.weather
        .add_effect("blizzard", WeatherKind::Snow, "south", 60)?;
    env.weather.set_active("storm", true)?;
    env.weather.set_intensity("storm", 85)?;
    let active = env.weather.active_effects().len();
    let expected_fingerprint = env.state_fingerprint()?;

    // Edge A: zero-length day rejected.
    let zero_day_ok = DayNightCycle::new(0, 1, 2, 0).is_err();

    // Edge B: dawn/dusk ordering enforced.
    let ordering_ok = DayNightCycle::new(480, 360, 120, 0).is_err()
        && DayNightCycle::new(480, 120, 600, 0).is_err();

    // Edge C: unknown weather id errors.
    let unknown_ok = env.weather.set_active("ghost", true).is_err()
        && env.weather.set_intensity("ghost", 10).is_err();

    let happy_ok = day_at_start
        && days_crossed == 1
        && night_after
        && phase == 0
        && active == 1
        && env.weather.get("storm").unwrap().intensity_pct == 85;

    ensure(happy_ok, "day/night wrap + weather toggle/intensity")?;
    ensure(zero_day_ok, "zero-length day rejected")?;
    ensure(ordering_ok, "dawn/dusk ordering enforced")?;
    ensure(unknown_ok, "unknown weather id rejected")?;

    let report = json!({
        "schema": "litd.engine.issue848.wc3_environment_fsv.v1",
        "issue": 848,
        "source_of_truth": run.report_path().display().to_string(),
        "environment": env,
        "state": {
            "fingerprint": expected_fingerprint,
            "days_crossed": days_crossed,
            "night_after": night_after,
            "active_weather": active,
        },
        "acceptance": {
            "happy_ok": happy_ok,
            "edge_a_zero_day": zero_day_ok,
            "edge_b_ordering": ordering_ok,
            "edge_c_unknown_weather": unknown_ok,
        }
    });

    let readback = run.write_report(&report)?;
    let persisted: Environment = serde_json::from_value(readback.json["environment"].clone())?;
    ensure(
        persisted.state_fingerprint()? == expected_fingerprint,
        "disk-readback environment fingerprint matches in-memory",
    )?;

    println!(
        "ISSUE848_WC3_ENVIRONMENT_FSV report={} sha256={} run_id={} days_crossed={} night={} active_weather={} fingerprint={}",
        readback.path.display(),
        readback.sha256,
        run.run_id(),
        days_crossed,
        night_after,
        active,
        expected_fingerprint
    );
    Ok(())
}
