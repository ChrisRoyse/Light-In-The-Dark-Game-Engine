use std::{
    fs,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};

use litd_hash::sha256_hex;

use crate::{
    EngineError,
    nav::{NavPath, verify_nav_path_integrity},
};

#[derive(Debug, Clone)]
pub struct NavPathFileReadback {
    pub path: PathBuf,
    pub bytes: usize,
    pub sha256: String,
    pub fnv1a64: String,
    pub path_result: NavPath,
}

pub fn write_nav_path_json(
    path: impl AsRef<Path>,
    nav_path: &NavPath,
) -> Result<NavPathFileReadback, EngineError> {
    verify_nav_path_integrity(nav_path)?;
    let path = path.as_ref();
    validate_path(path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            persistence_failed(
                "create_nav_path_parent",
                format!("{}: {error}", parent.display()),
            )
        })?;
    }
    let bytes = serde_json::to_vec_pretty(nav_path)
        .map_err(|error| persistence_failed("serialize_nav_path_json", error.to_string()))?;
    write_synced(path, &bytes)?;
    let readback = load_nav_path_json(path)?;
    if readback.path_result != *nav_path {
        return Err(EngineError::NavReadbackMismatch {
            field: "nav_path_json".to_string(),
            expected: nav_path.fnv1a64.clone(),
            actual: readback.fnv1a64,
        });
    }
    Ok(readback)
}

pub fn load_nav_path_json(path: impl AsRef<Path>) -> Result<NavPathFileReadback, EngineError> {
    let path = path.as_ref();
    validate_path(path)?;
    let bytes = fs::read(path).map_err(|error| {
        persistence_failed("read_nav_path_json", format!("{}: {error}", path.display()))
    })?;
    let path_result = serde_json::from_slice::<NavPath>(&bytes).map_err(|error| {
        persistence_failed(
            "deserialize_nav_path_json",
            format!("{}: {error}", path.display()),
        )
    })?;
    verify_nav_path_integrity(&path_result)?;
    Ok(NavPathFileReadback {
        path: path.to_path_buf(),
        bytes: bytes.len(),
        sha256: sha256_hex(&bytes),
        fnv1a64: path_result.fnv1a64.clone(),
        path_result,
    })
}

fn validate_path(path: &Path) -> Result<(), EngineError> {
    if path.as_os_str().is_empty() {
        return Err(persistence_failed(
            "nav_path_path",
            "path must be non-empty",
        ));
    }
    Ok(())
}

fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), EngineError> {
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(path)
        .map_err(|error| {
            persistence_failed("open_nav_path_json", format!("{}: {error}", path.display()))
        })?;
    file.write_all(bytes).map_err(|error| {
        persistence_failed(
            "write_nav_path_json",
            format!("{}: {error}", path.display()),
        )
    })?;
    file.sync_all().map_err(|error| {
        persistence_failed("sync_nav_path_json", format!("{}: {error}", path.display()))
    })?;
    Ok(())
}

fn persistence_failed(op: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::NavPersistenceFailed {
        op: op.into(),
        reason: reason.into(),
    }
}
