//! Wall-clock watchdog for the shared FSV example harness.
//!
//! A blocking Calyx lens/daemon/vault op once hung the content FSV examples for
//! ~5 hours with zero signal (#1712). This watchdog is armed once, from the
//! shared [`crate::fsv_artifacts::begin_issue_run`] path that EVERY example funnels
//! through, so any hang — wherever it originates — becomes a loud, bounded
//! self-abort instead of a silent stall that has to be killed by hand. Keeping it
//! in the shared harness (not per-example copies) is the fleet-wide multiplier the
//! issue asks for.

use std::io::{self, Write};
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

static WATCHDOG_ARMED: AtomicBool = AtomicBool::new(false);

/// Default wall-clock ceiling (seconds) an FSV example may run before the harness
/// self-aborts. FSV examples normally finish in seconds; 10 minutes is generous
/// headroom for the heaviest ONNX-backed run while still bounding a true hang.
const DEFAULT_FSV_WATCHDOG_SECS: u64 = 600;
/// Override the budget; `0` disables the watchdog (e.g. under a debugger).
const FSV_WATCHDOG_ENV: &str = "LITD_FSV_WATCHDOG_SECS";
/// Conventional timeout exit status (matches GNU `timeout`), so a hung example is
/// greppable and distinct from an ordinary assertion failure.
const FSV_WATCHDOG_EXIT_CODE: i32 = 124;

/// Resolve the watchdog budget. A missing/blank/unparseable value falls back to
/// the default; `0` disables the watchdog entirely.
pub fn fsv_watchdog_budget() -> Option<Duration> {
    match std::env::var(FSV_WATCHDOG_ENV) {
        Ok(raw) => match raw.trim().parse::<u64>() {
            Ok(0) => None,
            Ok(secs) => Some(Duration::from_secs(secs)),
            Err(_) => Some(Duration::from_secs(DEFAULT_FSV_WATCHDOG_SECS)),
        },
        Err(_) => Some(Duration::from_secs(DEFAULT_FSV_WATCHDOG_SECS)),
    }
}

/// Spawn a single detached watchdog thread that aborts the process with a
/// diagnostic if the example has not exited within the budget. Idempotent: only
/// the first call per process arms it. The thread is a daemon — a normally
/// completing example exits (dropping the thread) long before it fires.
pub(crate) fn arm_fsv_watchdog(issue_slug: &str) {
    if WATCHDOG_ARMED.swap(true, Ordering::SeqCst) {
        return;
    }
    let Some(budget) = fsv_watchdog_budget() else {
        return;
    };
    let slug = issue_slug.to_string();
    let started = Instant::now();
    let spawned = thread::Builder::new()
        .name("fsv-watchdog".to_string())
        .spawn(move || {
            thread::sleep(budget);
            let mut stderr = io::stderr().lock();
            let _ = writeln!(
                stderr,
                "LITD_FSV_WATCHDOG_TIMEOUT issue={slug} elapsed_secs={:.1} budget_secs={} \
                 exit_code={FSV_WATCHDOG_EXIT_CODE}: FSV example exceeded its wall-clock bound \
                 and is being aborted. This is almost certainly an unbounded blocking Calyx \
                 lens/daemon/vault operation (#1712) - check the durable vault lock \
                 (CALYX_ASTER_LOCK_TIMEOUT) and the ONNX/measurement panel path. Raise or \
                 disable via {FSV_WATCHDOG_ENV}.",
                started.elapsed().as_secs_f64(),
                budget.as_secs(),
            );
            let _ = stderr.flush();
            process::exit(FSV_WATCHDOG_EXIT_CODE);
        });
    if spawned.is_err() {
        // Could not spawn the watchdog thread; do not mask that — leave it
        // disarmed so a later call can retry rather than silently believing the
        // process is guarded.
        WATCHDOG_ARMED.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_defaults_disables_and_overrides() {
        // SAFETY: unit test mutates a scoped, test-only env var and restores it.
        unsafe { std::env::remove_var(FSV_WATCHDOG_ENV) };
        assert_eq!(
            fsv_watchdog_budget(),
            Some(Duration::from_secs(DEFAULT_FSV_WATCHDOG_SECS))
        );
        unsafe { std::env::set_var(FSV_WATCHDOG_ENV, "0") };
        assert_eq!(fsv_watchdog_budget(), None);
        unsafe { std::env::set_var(FSV_WATCHDOG_ENV, "42") };
        assert_eq!(fsv_watchdog_budget(), Some(Duration::from_secs(42)));
        unsafe { std::env::set_var(FSV_WATCHDOG_ENV, "not-a-number") };
        assert_eq!(
            fsv_watchdog_budget(),
            Some(Duration::from_secs(DEFAULT_FSV_WATCHDOG_SECS))
        );
        unsafe { std::env::remove_var(FSV_WATCHDOG_ENV) };
    }
}
