//! Full-State-Verification harness for WC3-parity timers + timer windows (#841).
//!
//! Drives a real timer set (one-shot + periodic), advances it across sim ticks, and
//! renders a presentation timer window, then reads the timer set back FROM DISK and
//! proves the persisted state fingerprints identically. Every acceptance boolean gates
//! the process exit (#800 sec 2).
//!
//! Minimal-sufficient dataset (#800 sec 1): one one-shot timer (proves fire-once-then-
//! stop), one periodic timer advanced past several periods in a single step (proves the
//! multi-crossing resolver), plus three edge cases (empty-set advance, zero period,
//! unknown-timer window render). Together these hit every timer branch.

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    wc3_timers::{Timer, TimerMode, TimerSet, TimerWindow},
};
use serde_json::json;

fn ensure(condition: bool, message: &str) -> Result<(), Box<dyn std::error::Error>> {
    if condition {
        Ok(())
    } else {
        Err(format!("ISSUE841 acceptance failed: {message}").into())
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue841_wc3_timers")?;

    let ticks_per_second = 32u32;
    let mut set = TimerSet::new();
    set.insert(Timer::start(
        "boss_spawn",
        TimerMode::OneShot,
        3 * ticks_per_second as u64,
    )?)?;
    set.insert(Timer::start(
        "gold_tick",
        TimerMode::Periodic,
        ticks_per_second as u64,
    )?)?;

    // Advance 2.5s: gold_tick fires twice, boss_spawn not yet.
    let fired_first = set.advance((ticks_per_second as u64 * 5) / 2);
    // Advance another 0.5s: boss_spawn (at 3s) fires once and stops; gold_tick fires once.
    let fired_second = set.advance(ticks_per_second as u64 / 2);

    let gold_fired_total: u64 = [&fired_first, &fired_second]
        .iter()
        .flat_map(|batch| batch.iter())
        .filter(|f| f.id == "gold_tick")
        .map(|f| f.fire_count)
        .sum();
    let boss_expired = set.get("boss_spawn").unwrap().expired;

    // Presentation: render the boss timer window (still counting because it just
    // expired -> 00:00).
    let window = TimerWindow {
        id: "boss_window".to_string(),
        timer_id: "boss_spawn".to_string(),
        title: "Boss Spawn".to_string(),
    };
    let view = window.render(&set, ticks_per_second)?;
    let expected_fingerprint = set.state_fingerprint()?;

    // Edge A: empty set advance fires nothing but still advances the clock.
    let mut empty = TimerSet::new();
    let empty_fired = empty.advance(1_000);
    let edge_a_ok = empty_fired.is_empty() && empty.tick == 1_000;

    // Edge B: zero period rejected.
    let edge_b_ok = Timer::start("bad", TimerMode::OneShot, 0).is_err();

    // Edge C: window bound to an unknown timer errors.
    let edge_c_ok = TimerWindow {
        id: "w".to_string(),
        timer_id: "nope".to_string(),
        title: "x".to_string(),
    }
    .render(&set, ticks_per_second)
    .is_err();

    let happy_ok = gold_fired_total == 3 && boss_expired && view.expired;

    ensure(happy_ok, "one-shot + periodic firing and window render")?;
    ensure(edge_a_ok, "empty-set advance fires nothing")?;
    ensure(edge_b_ok, "zero period rejected")?;
    ensure(edge_c_ok, "unknown-timer window render rejected")?;

    let report = json!({
        "schema": "litd.engine.issue841.wc3_timers_fsv.v1",
        "issue": 841,
        "source_of_truth": run.report_path().display().to_string(),
        "timer_set": set,
        "window_view": view,
        "state": { "fingerprint": expected_fingerprint, "gold_fired_total": gold_fired_total },
        "acceptance": {
            "happy_ok": happy_ok,
            "edge_a_empty_advance": edge_a_ok,
            "edge_b_zero_period_rejected": edge_b_ok,
            "edge_c_unknown_window_rejected": edge_c_ok,
        }
    });

    let readback = run.write_report(&report)?;
    let persisted_set: TimerSet = serde_json::from_value(readback.json["timer_set"].clone())?;
    let persisted_fingerprint = persisted_set.state_fingerprint()?;
    ensure(
        persisted_fingerprint == expected_fingerprint,
        "disk-readback timer set fingerprint matches in-memory",
    )?;

    println!(
        "ISSUE841_WC3_TIMERS_FSV report={} sha256={} run_id={} gold_fired={} boss_expired={} window_display={} fingerprint={} disk_fingerprint={}",
        readback.path.display(),
        readback.sha256,
        run.run_id(),
        gold_fired_total,
        boss_expired,
        view.remaining_display,
        expected_fingerprint,
        persisted_fingerprint
    );
    Ok(())
}
