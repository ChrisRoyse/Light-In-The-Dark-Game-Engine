use calyx_core::{CalyxError, Result};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, TryLockError as MutexTryLockError};

static PROCESS_LOCKS: OnceLock<Mutex<BTreeMap<PathBuf, &'static Mutex<()>>>> = OnceLock::new();

pub(crate) struct FileLockGuard {
    _process_guard: MutexGuard<'static, ()>,
    _file: File,
}

impl FileLockGuard {
    pub(crate) fn acquire(path: &Path) -> Result<Self> {
        let key = lock_key(path)?;
        let process_guard = process_mutex(&key)
            .lock()
            .map_err(|_| CalyxError::backpressure("file lock mutex poisoned"))?;
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(path)
            .map_err(|error| CalyxError::disk_pressure(format!("open lock file: {error}")))?;
        file.lock()
            .map_err(|error| CalyxError::backpressure(format!("lock file: {error}")))?;
        Ok(Self {
            _process_guard: process_guard,
            _file: file,
        })
    }

    pub(crate) fn try_acquire(path: &Path) -> Result<Self> {
        let key = lock_key(path)?;
        let process_guard = match process_mutex(&key).try_lock() {
            Ok(guard) => guard,
            Err(MutexTryLockError::WouldBlock) => {
                return Err(CalyxError::backpressure(format!(
                    "file lock already held in process: {}",
                    key.display()
                )));
            }
            Err(MutexTryLockError::Poisoned(_)) => {
                return Err(CalyxError::backpressure("file lock mutex poisoned"));
            }
        };
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(path)
            .map_err(|error| CalyxError::disk_pressure(format!("open lock file: {error}")))?;
        match file.try_lock() {
            Ok(()) => Ok(Self {
                _process_guard: process_guard,
                _file: file,
            }),
            Err(std::fs::TryLockError::WouldBlock) => Err(CalyxError::backpressure(format!(
                "file lock already held by another process: {}",
                key.display()
            ))),
            Err(std::fs::TryLockError::Error(error)) => {
                Err(CalyxError::disk_pressure(format!("lock file: {error}")))
            }
        }
    }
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
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn try_acquire_fails_loud_when_process_lock_is_held() {
        let path = lock_path("process-held");
        let held = FileLockGuard::acquire(&path).unwrap();

        let error = match FileLockGuard::try_acquire(&path) {
            Ok(_) => panic!("try_acquire unexpectedly succeeded while lock was held"),
            Err(error) => error,
        };

        assert_eq!(error.code, "CALYX_BACKPRESSURE");
        assert!(error.message.contains("file lock already held"));
        drop(held);
        assert!(FileLockGuard::try_acquire(&path).is_ok());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    fn lock_path(name: &str) -> PathBuf {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "calyx-file-lock-{name}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("durable.commit.lock")
    }
}
