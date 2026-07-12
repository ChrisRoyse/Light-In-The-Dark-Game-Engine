use calyx_core::{CalyxError, Result};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

static PROCESS_LOCKS: OnceLock<Mutex<BTreeMap<PathBuf, &'static Mutex<()>>>> = OnceLock::new();

/// Wall-clock bound (seconds) for acquiring a durable vault lock before failing
/// closed. Overridable via `CALYX_ASTER_LOCK_TIMEOUT_SECS` so heavy fleet
/// contention can be given more headroom without recompiling. A blocking
/// acquire is forbidden (#1712): a 5-hour silent hang gives zero signal, so the
/// lock ALWAYS has a deadline and errors loudly with the path, op, and elapsed.
const DEFAULT_LOCK_TIMEOUT_SECS: u64 = 120;
const LOCK_TIMEOUT_ENV: &str = "CALYX_ASTER_LOCK_TIMEOUT_SECS";
const LOCK_POLL_INTERVAL: Duration = Duration::from_millis(25);

pub(crate) struct FileLockGuard {
    _process_guard: MutexGuard<'static, ()>,
    _file: File,
}

impl FileLockGuard {
    pub(crate) fn acquire(path: &Path) -> Result<Self> {
        let key = lock_key(path)?;
        let budget = lock_timeout();
        // In-process serialization first: many threads in ONE process share the
        // advisory OS lock's fate, so a bounded in-process mutex keeps the
        // failure diagnosable (which thread is holding it) instead of a raw
        // blocking park.
        let process_guard = acquire_process_guard(&key, path, budget)?;
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(path)
            .map_err(|error| CalyxError::disk_pressure(format!("open lock file: {error}")))?;
        acquire_file_lock(&file, path, budget)?;
        Ok(Self {
            _process_guard: process_guard,
            _file: file,
        })
    }
}

/// Resolve the acquire deadline. A missing/blank/unparseable value falls back to
/// the default; `0` is treated as the default too, because an unbounded wait is
/// never a valid configuration under the fail-fast doctrine.
fn lock_timeout() -> Duration {
    let secs = std::env::var(LOCK_TIMEOUT_ENV)
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .unwrap_or(DEFAULT_LOCK_TIMEOUT_SECS);
    Duration::from_secs(secs)
}

fn acquire_process_guard(
    key: &Path,
    lock_path: &Path,
    budget: Duration,
) -> Result<MutexGuard<'static, ()>> {
    let mutex = process_mutex(key);
    let started = Instant::now();
    loop {
        match mutex.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(std::sync::TryLockError::Poisoned(_)) => {
                return Err(CalyxError::backpressure(format!(
                    "CALYX_ASTER_LOCK_TIMEOUT: in-process guard for durable vault lock {} is \
                     poisoned (a prior holder panicked); op=acquire_process_guard",
                    lock_path.display()
                )));
            }
            Err(std::sync::TryLockError::WouldBlock) => {
                let elapsed = started.elapsed();
                if elapsed >= budget {
                    return Err(lock_timeout_error(
                        lock_path,
                        "acquire_process_guard",
                        elapsed,
                        budget,
                        "another thread in THIS process holds the durable vault lock",
                    ));
                }
                std::thread::sleep(remaining_poll(started, budget));
            }
        }
    }
}

fn acquire_file_lock(file: &File, lock_path: &Path, budget: Duration) -> Result<()> {
    let started = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(()),
            Err(std::fs::TryLockError::Error(error)) => {
                return Err(CalyxError::backpressure(format!(
                    "lock file {}: {error}",
                    lock_path.display()
                )));
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                let elapsed = started.elapsed();
                if elapsed >= budget {
                    return Err(lock_timeout_error(
                        lock_path,
                        "acquire_file_lock",
                        elapsed,
                        budget,
                        "another PROCESS (likely a parallel FSV example or fleet agent) holds \
                         the durable vault lock",
                    ));
                }
                std::thread::sleep(remaining_poll(started, budget));
            }
        }
    }
}

/// Never oversleep past the deadline, so the reported `elapsed` stays tight to
/// the configured bound instead of drifting a whole poll interval past it.
fn remaining_poll(started: Instant, budget: Duration) -> Duration {
    budget
        .checked_sub(started.elapsed())
        .map(|remaining| remaining.min(LOCK_POLL_INTERVAL))
        .unwrap_or(Duration::ZERO)
}

fn lock_timeout_error(
    lock_path: &Path,
    op: &str,
    elapsed: Duration,
    budget: Duration,
    cause: &str,
) -> CalyxError {
    CalyxError::backpressure(format!(
        "CALYX_ASTER_LOCK_TIMEOUT: durable vault lock {} not acquired after {:.2}s \
         (bound {}s, op={op}); {cause}. Retry with backoff or raise {LOCK_TIMEOUT_ENV}. \
         Fail-fast per #1712 (never block unbounded).",
        lock_path.display(),
        elapsed.as_secs_f64(),
        budget.as_secs(),
    ))
}

fn process_mutex(path: &Path) -> &'static Mutex<()> {
    let locks = PROCESS_LOCKS.get_or_init(|| Mutex::new(BTreeMap::new()));
    let mut locks = locks.lock().expect("file lock registry poisoned");
    if let Some(lock) = locks.get(path) {
        return lock;
    }
    let lock = Box::leak(Box::new(Mutex::new(())));
    locks.insert(path.to_path_buf(), lock);
    lock
}

fn lock_key(path: &Path) -> Result<PathBuf> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| CalyxError::disk_pressure(format!("create lock dir: {error}")))?;
        let parent = parent.canonicalize().map_err(|error| {
            CalyxError::disk_pressure(format!("canonicalize lock dir: {error}"))
        })?;
        let name = path
            .file_name()
            .ok_or_else(|| CalyxError::disk_pressure("lock path has no file name"))?;
        return Ok(parent.join(name));
    }
    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_lock_path(tag: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "calyx_aster_file_lock_{tag}_{}_{}",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        dir.push("durable.commit.lock");
        dir
    }

    #[test]
    fn lock_timeout_defaults_when_env_absent_or_zero() {
        // SAFETY: unit test mutates a scoped, test-only env var and restores it.
        unsafe { std::env::remove_var(LOCK_TIMEOUT_ENV) };
        assert_eq!(
            lock_timeout(),
            Duration::from_secs(DEFAULT_LOCK_TIMEOUT_SECS)
        );
        unsafe { std::env::set_var(LOCK_TIMEOUT_ENV, "0") };
        assert_eq!(
            lock_timeout(),
            Duration::from_secs(DEFAULT_LOCK_TIMEOUT_SECS)
        );
        unsafe { std::env::set_var(LOCK_TIMEOUT_ENV, "7") };
        assert_eq!(lock_timeout(), Duration::from_secs(7));
        unsafe { std::env::remove_var(LOCK_TIMEOUT_ENV) };
    }

    #[test]
    fn held_file_lock_fails_fast_with_bound_not_hang() {
        let path = unique_lock_path("filelock");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // Simulate ANOTHER process holding the OS advisory lock by opening a
        // second handle and taking the exclusive lock directly.
        let holder = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(&path)
            .unwrap();
        holder.lock().unwrap();

        let started = Instant::now();
        // Bypass the process mutex (which is free here) and prove the FILE lock
        // deadline fires: budget 1s, must error, must not exceed a small margin.
        let contender = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(&path)
            .unwrap();
        let result = acquire_file_lock(&contender, &path, Duration::from_secs(1));
        let elapsed = started.elapsed();
        holder.unlock().unwrap();

        let error = result.expect_err("held lock must fail, never hang");
        assert!(
            error.to_string().contains("CALYX_ASTER_LOCK_TIMEOUT"),
            "error must name the timeout code: {error}"
        );
        assert!(
            error.to_string().contains(&path.display().to_string()),
            "error must name the lock path: {error}"
        );
        assert!(
            elapsed < Duration::from_secs(5),
            "must fail fast near the 1s bound, took {elapsed:?}"
        );
    }

    #[test]
    fn free_lock_acquires_and_releases_then_reacquires() {
        let path = unique_lock_path("happy");
        {
            let _guard = FileLockGuard::acquire(&path).unwrap();
        }
        // After the guard drops, a second acquire must succeed promptly.
        let started = Instant::now();
        let _guard = FileLockGuard::acquire(&path).unwrap();
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
