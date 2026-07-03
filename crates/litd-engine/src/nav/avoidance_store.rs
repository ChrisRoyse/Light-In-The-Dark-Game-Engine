use std::{
    fs,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};

use litd_hash::sha256_hex;

use crate::{
    EngineError,
    nav::{NavAvoidanceResolution, verify_avoidance_resolution},
};

#[derive(Debug, Clone)]
pub struct NavAvoidanceFileReadback {
    pub path: PathBuf,
    pub bytes: usize,
    pub sha256: String,
    pub state_fnv1a64: String,
    pub resolution: NavAvoidanceResolution,
}

pub fn write_avoidance_json(
    path: impl AsRef<Path>,
    resolution: &NavAvoidanceResolution,
) -> Result<NavAvoidanceFileReadback, EngineError> {
    verify_avoidance_resolution(resolution)?;
    let path = path.as_ref();
    validate_path(path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            persistence_failed(
                "create_avoidance_parent",
                format!("{}: {error}", parent.display()),
            )
        })?;
    }
    let bytes = serde_json::to_vec_pretty(resolution)
        .map_err(|error| persistence_failed("serialize_avoidance_json", error.to_string()))?;
    write_synced(path, &bytes)?;
    let readback = load_avoidance_json(path)?;
    if readback.resolution != *resolution {
        return Err(EngineError::NavReadbackMismatch {
            field: "avoidance_json".to_string(),
            expected: resolution.state_fnv1a64.clone(),
            actual: readback.state_fnv1a64,
        });
    }
    Ok(readback)
}

pub fn load_avoidance_json(
    path: impl AsRef<Path>,
) -> Result<NavAvoidanceFileReadback, EngineError> {
    let path = path.as_ref();
    validate_path(path)?;
    let bytes = fs::read(path).map_err(|error| {
        persistence_failed(
            "read_avoidance_json",
            format!("{}: {error}", path.display()),
        )
    })?;
    let resolution = serde_json::from_slice::<NavAvoidanceResolution>(&bytes).map_err(|error| {
        persistence_failed(
            "deserialize_avoidance_json",
            format!("{}: {error}", path.display()),
        )
    })?;
    verify_avoidance_resolution(&resolution)?;
    Ok(NavAvoidanceFileReadback {
        path: path.to_path_buf(),
        bytes: bytes.len(),
        sha256: sha256_hex(&bytes),
        state_fnv1a64: resolution.state_fnv1a64.clone(),
        resolution,
    })
}

fn validate_path(path: &Path) -> Result<(), EngineError> {
    if path.as_os_str().is_empty() {
        return Err(persistence_failed(
            "avoidance_path",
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
            persistence_failed(
                "open_avoidance_json",
                format!("{}: {error}", path.display()),
            )
        })?;
    file.write_all(bytes).map_err(|error| {
        persistence_failed(
            "write_avoidance_json",
            format!("{}: {error}", path.display()),
        )
    })?;
    file.sync_all().map_err(|error| {
        persistence_failed(
            "sync_avoidance_json",
            format!("{}: {error}", path.display()),
        )
    })?;
    Ok(())
}

fn persistence_failed(op: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::NavPersistenceFailed {
        op: op.into(),
        reason: reason.into(),
    }
}
