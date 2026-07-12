// #1712 lock/watchdog fail-fast FSV. Self-contained and headless (no ONNX): it
// exercises the real EngineCalyxDatabase persistence path plus the raw durable
// commit lock to PROVE that a contended vault lock now fails fast with a
// structured `CALYX_ASTER_LOCK_TIMEOUT` instead of the ~5-hour silent hang the
// issue reported, and that the shared FSV harness wall-clock watchdog is armed
// and configurable.
//
// Source of truth: the persisted Aster rows (sha256 readback) and the actual
// error string returned by `put_record` while a second handle holds the vault's
// `locks/durable.commit.lock`. Before/after state is printed for three edges.

use std::fs::{File, OpenOptions};
use std::time::{Duration, Instant};

use litd_engine::calyx_persistence::{
    EngineCalyxDatabase, EngineCalyxDatabaseConfig, EngineCalyxRecord, EngineCalyxRecordKind,
};
use litd_engine::fsv_artifacts::{begin_issue_run, fsv_watchdog_budget};
use serde_json::json;

const LOCK_TIMEOUT_ENV: &str = "CALYX_ASTER_LOCK_TIMEOUT_SECS";
const WATCHDOG_ENV: &str = "LITD_FSV_WATCHDOG_SECS";
const ALPHA_ID: &str = "world.issue1712.alpha";
const BETA_ID: &str = "world.issue1712.beta";

fn probe_record(id: &str, marker: &str) -> EngineCalyxRecord {
    EngineCalyxRecord::new(
        EngineCalyxRecordKind::World,
        id,
        json!({ "schema": "litd.issue1712.lock_probe.v1", "marker": marker }),
        json!({ "source_issue": 1712, "author": "issue1712_fsv", "marker": marker }),
    )
}

fn row_present(database: &EngineCalyxDatabase, id: &str) -> bool {
    database
        .get_record(EngineCalyxRecordKind::World, id)
        .is_ok()
}

/// SAFETY: this FSV binary is single-threaded and owns its process env; each call
/// is immediately followed by the operation that reads it.
fn set_env(name: &str, value: &str) {
    unsafe { std::env::set_var(name, value) };
}

fn remove_env(name: &str) {
    unsafe { std::env::remove_var(name) };
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue1712_lock_fail_fast")?;
    let vault_dir = run.artifact_dir("calyx-vault")?;
    let database = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir))?;

    // EDGE 1 (happy path): a free lock persists and reads back.
    let alpha_before = row_present(&database, ALPHA_ID);
    let alpha_put = database.put_record(&probe_record(ALPHA_ID, "alpha"))?;
    let alpha_get = database.get_record(EngineCalyxRecordKind::World, ALPHA_ID)?;
    let alpha_after = row_present(&database, ALPHA_ID);
    let alpha_sha_stable = alpha_put.sha256 == alpha_get.sha256;

    let lock_path = vault_dir.join("locks").join("durable.commit.lock");
    if !lock_path.is_file() {
        return Err(format!(
            "expected durable commit lock at {} after the first write; the write path did not \
             engage the durable backend, so this FSV cannot prove the lock timeout",
            lock_path.display()
        )
        .into());
    }

    // EDGE 2 (contended lock): another handle holds the OS advisory lock, a 1s
    // budget must produce a structured timeout FAST and write nothing.
    set_env(LOCK_TIMEOUT_ENV, "1");
    let holder: File = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(&lock_path)?;
    holder.lock()?;

    let beta_before = row_present(&database, BETA_ID);
    let started = Instant::now();
    let contended = database.put_record(&probe_record(BETA_ID, "beta"));
    let contended_elapsed = started.elapsed();
    holder.unlock()?;
    drop(holder);

    let contended_error = match contended {
        Ok(readback) => {
            return Err(format!(
                "put_record SUCCEEDED (seq {}) while the durable lock was held — the timeout \
                 guard did not engage; a contended write must fail closed",
                readback.seq
            )
            .into());
        }
        Err(error) => error.to_string(),
    };
    let beta_after_timeout = row_present(&database, BETA_ID);
    let names_timeout_code = contended_error.contains("CALYX_ASTER_LOCK_TIMEOUT");
    let names_lock_path = contended_error.contains(
        lock_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("durable.commit.lock"),
    );
    let bounded = contended_elapsed < Duration::from_secs(15);

    // EDGE 3 (recovery): once the lock is free the same write succeeds; the
    // earlier timeout left no partial row.
    remove_env(LOCK_TIMEOUT_ENV);
    let beta_put = database.put_record(&probe_record(BETA_ID, "beta"))?;
    let beta_get = database.get_record(EngineCalyxRecordKind::World, BETA_ID)?;
    let beta_recovered = beta_put.sha256 == beta_get.sha256;

    // Watchdog config readback: default armed, `0` disables, explicit override.
    remove_env(WATCHDOG_ENV);
    let watchdog_default = fsv_watchdog_budget().map(|budget| budget.as_secs());
    set_env(WATCHDOG_ENV, "0");
    let watchdog_disabled = fsv_watchdog_budget().map(|budget| budget.as_secs());
    set_env(WATCHDOG_ENV, "42");
    let watchdog_override = fsv_watchdog_budget().map(|budget| budget.as_secs());
    remove_env(WATCHDOG_ENV);

    let report = json!({
        "schema": "litd.issue1712.lock_fail_fast_fsv.v1",
        "issue": 1712,
        "source_of_truth": {
            "report_path": run.report_path().display().to_string(),
            "calyx_vault_dir": vault_dir.display().to_string(),
            "durable_commit_lock": lock_path.display().to_string(),
        },
        "sufficiency_argument": "One durable vault under a deliberately-held commit lock proves \
            the whole class: every Aster read/write funnels through FileLockGuard::acquire, so a \
            bounded, structured failure here means no lens/daemon/vault op can hang unbounded. \
            The happy and recovery edges prove the guard adds no cost when the lock is free and \
            leaves no partial state after a timeout.",
        "edges": {
            "happy_path_free_lock": {
                "before_row_present": alpha_before,
                "after_row_present": alpha_after,
                "put_sha256": alpha_put.sha256,
                "get_sha256": alpha_get.sha256,
                "sha256_stable": alpha_sha_stable,
            },
            "contended_lock_fail_fast": {
                "before_row_present": beta_before,
                "after_timeout_row_present": beta_after_timeout,
                "state_unchanged": beta_before == beta_after_timeout,
                "elapsed_secs": contended_elapsed.as_secs_f64(),
                "bounded_under_15s": bounded,
                "names_timeout_code": names_timeout_code,
                "names_lock_path": names_lock_path,
                "error": contended_error,
            },
            "recovery_after_release": {
                "put_sha256": beta_put.sha256,
                "get_sha256": beta_get.sha256,
                "row_present": row_present(&database, BETA_ID),
                "sha256_stable": beta_recovered,
            },
        },
        "watchdog": {
            "env": WATCHDOG_ENV,
            "default_secs": watchdog_default,
            "disabled_when_zero": watchdog_disabled,
            "override_secs": watchdog_override,
        },
    });

    require_true("happy.sha256_stable", alpha_sha_stable)?;
    require_true("happy.before_absent", !alpha_before)?;
    require_true("happy.after_present", alpha_after)?;
    require_true("contended.names_timeout_code", names_timeout_code)?;
    require_true("contended.names_lock_path", names_lock_path)?;
    require_true("contended.bounded_under_15s", bounded)?;
    require_true(
        "contended.state_unchanged",
        beta_before == beta_after_timeout,
    )?;
    require_true("contended.wrote_nothing", !beta_after_timeout)?;
    require_true("recovery.sha256_stable", beta_recovered)?;
    require_eq_u64("watchdog.default_secs", watchdog_default, Some(600))?;
    require_eq_u64("watchdog.disabled_when_zero", watchdog_disabled, None)?;
    require_eq_u64("watchdog.override_secs", watchdog_override, Some(42))?;

    let readback = run.write_report(&report)?;
    let edges = &readback.json["edges"];
    println!(
        "ISSUE1712_LOCK_FAIL_FAST_FSV report={} sha256={} contended_elapsed_secs={} timeout_code={} bounded={} wrote_nothing={} recovered={} watchdog_default={:?} watchdog_disabled={:?}",
        readback.path.display(),
        readback.sha256,
        edges["contended_lock_fail_fast"]["elapsed_secs"],
        edges["contended_lock_fail_fast"]["names_timeout_code"],
        edges["contended_lock_fail_fast"]["bounded_under_15s"],
        !beta_after_timeout,
        edges["recovery_after_release"]["sha256_stable"],
        watchdog_default,
        watchdog_disabled,
    );
    Ok(())
}

fn require_true(field: &str, value: bool) -> Result<(), Box<dyn std::error::Error>> {
    if value {
        return Ok(());
    }
    Err(format!("issue1712 FSV assertion failed: {field} expected true").into())
}

fn require_eq_u64(
    field: &str,
    actual: Option<u64>,
    expected: Option<u64>,
) -> Result<(), Box<dyn std::error::Error>> {
    if actual == expected {
        return Ok(());
    }
    Err(
        format!("issue1712 FSV assertion failed: {field} expected {expected:?}, got {actual:?}")
            .into(),
    )
}
