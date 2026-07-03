use std::{
    fs,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};

use litd_hash::sha256_hex;

use crate::{
    EngineError,
    nav::{BakedNavMesh, verify_navmesh_integrity},
};

#[derive(Debug, Clone)]
pub struct NavMeshFileReadback {
    pub path: PathBuf,
    pub bytes: usize,
    pub sha256: String,
    pub fnv1a64: String,
    pub navmesh: BakedNavMesh,
}

pub fn write_navmesh_json(
    path: impl AsRef<Path>,
    navmesh: &BakedNavMesh,
) -> Result<NavMeshFileReadback, EngineError> {
    verify_navmesh_integrity(navmesh)?;
    let path = path.as_ref();
    validate_path(path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            persistence_failed(
                "create_navmesh_parent",
                format!("{}: {error}", parent.display()),
            )
        })?;
    }
    let bytes = serde_json::to_vec_pretty(navmesh)
        .map_err(|error| persistence_failed("serialize_navmesh_json", error.to_string()))?;
    write_synced(path, &bytes)?;
    let readback = load_navmesh_json(path)?;
    if readback.navmesh != *navmesh {
        return Err(EngineError::NavReadbackMismatch {
            field: "navmesh_json".to_string(),
            expected: navmesh.fnv1a64.clone(),
            actual: readback.fnv1a64,
        });
    }
    Ok(readback)
}

pub fn load_navmesh_json(path: impl AsRef<Path>) -> Result<NavMeshFileReadback, EngineError> {
    let path = path.as_ref();
    validate_path(path)?;
    let bytes = fs::read(path).map_err(|error| {
        persistence_failed("read_navmesh_json", format!("{}: {error}", path.display()))
    })?;
    let navmesh = serde_json::from_slice::<BakedNavMesh>(&bytes).map_err(|error| {
        persistence_failed(
            "deserialize_navmesh_json",
            format!("{}: {error}", path.display()),
        )
    })?;
    verify_navmesh_integrity(&navmesh)?;
    Ok(NavMeshFileReadback {
        path: path.to_path_buf(),
        bytes: bytes.len(),
        sha256: sha256_hex(&bytes),
        fnv1a64: navmesh.fnv1a64.clone(),
        navmesh,
    })
}

fn validate_path(path: &Path) -> Result<(), EngineError> {
    if path.as_os_str().is_empty() {
        return Err(persistence_failed("navmesh_path", "path must be non-empty"));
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
            persistence_failed("open_navmesh_json", format!("{}: {error}", path.display()))
        })?;
    file.write_all(bytes).map_err(|error| {
        persistence_failed("write_navmesh_json", format!("{}: {error}", path.display()))
    })?;
    file.sync_all().map_err(|error| {
        persistence_failed("sync_navmesh_json", format!("{}: {error}", path.display()))
    })?;
    Ok(())
}

fn persistence_failed(op: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::NavPersistenceFailed {
        op: op.into(),
        reason: reason.into(),
    }
}
