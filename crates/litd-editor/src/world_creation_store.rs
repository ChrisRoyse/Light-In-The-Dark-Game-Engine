use std::{
    env, fs,
    path::{Path, PathBuf},
};

use calyx_aster::{cf::ColumnFamily, plain_column::PlainColumn, vault::AsterVault};
use calyx_core::{SystemClock, VaultId};
use litd_engine::EngineError;

use super::{EditorWorldRecord, invalid_world_creation, validate_world_record};

pub const WORLD_STATE_ENV: &str = "LITD_EDITOR_WORLD_STATE";
pub const WORLD_ASTER_ENV: &str = "LITD_EDITOR_WORLD_ASTER";
pub const WORLD_ASTER_COLLECTION: &str = "litd_editor_worlds";
pub const WORLD_ASTER_ROW_PREFIX: &str = "world/";
pub const WORLD_ASTER_COLUMN: &[u8] = b"world_record_json";
const WORLD_VAULT_ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
const WORLD_VAULT_PURPOSE: &[u8] = b"litd-editor-world-creation-issue1210";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldAsterReadback {
    pub bytes: Vec<u8>,
    pub seq: u64,
    pub graph_rows: usize,
    pub cell_key: String,
    pub index_key: String,
}

pub fn state_path_from_env() -> Result<PathBuf, EngineError> {
    env_path(WORLD_STATE_ENV, default_state_path())
}

pub fn aster_dir_from_env() -> Result<PathBuf, EngineError> {
    env_path(WORLD_ASTER_ENV, default_aster_dir())
}

pub fn default_state_path() -> PathBuf {
    workspace_root()
        .join("tmp")
        .join("litd-editor-world-current.json")
}

pub fn default_aster_dir() -> PathBuf {
    workspace_root().join("tmp").join("litd-editor-world-aster")
}

pub fn write_world_record(
    state_path: &Path,
    aster_dir: &Path,
    record: &EditorWorldRecord,
) -> Result<WorldAsterReadback, EngineError> {
    validate_world_record(record)?;
    let bytes =
        serde_json::to_vec_pretty(record).map_err(|error| EngineError::SerializationFailed {
            format: "json",
            reason: format!("serialize world record: {error}"),
        })?;
    write_state_file(state_path, &bytes)?;
    let readback = write_aster_record(aster_dir, &record.spec.calyx_document_id, &bytes)?;
    if readback.bytes != bytes {
        return invalid_world_creation(
            "aster.readback",
            "Aster world_record_json bytes did not match serialized world record",
        );
    }
    verify_json_mirror(state_path, &bytes)?;
    Ok(readback)
}

pub fn read_world_record(
    aster_dir: &Path,
    calyx_document_id: &str,
) -> Result<Option<WorldAsterReadback>, EngineError> {
    let vault = open_aster(aster_dir)?;
    let column = PlainColumn::new(&vault, WORLD_ASTER_COLLECTION)
        .map_err(|error| world_store_error("aster.column", error))?;
    let seq = vault.latest_seq();
    let row_key = row_key(calyx_document_id)?;
    let value = column
        .get(seq, &row_key, WORLD_ASTER_COLUMN)
        .map_err(|error| world_store_error("aster.get", error))?;
    let Some(bytes) = value else {
        return Ok(None);
    };
    let raw = vault
        .scan_cf_at(seq, ColumnFamily::Graph)
        .map_err(|error| world_store_error("aster.graph_scan", error))?;
    Ok(Some(WorldAsterReadback {
        bytes,
        seq,
        graph_rows: raw.len(),
        cell_key: "loaded".to_string(),
        index_key: "loaded".to_string(),
    }))
}

pub fn parse_world_record(bytes: &[u8]) -> Result<EditorWorldRecord, EngineError> {
    let record = serde_json::from_slice::<EditorWorldRecord>(bytes).map_err(|error| {
        EngineError::SerializationFailed {
            format: "json",
            reason: format!("parse world record: {error}"),
        }
    })?;
    validate_world_record(&record)?;
    Ok(record)
}

fn write_aster_record(
    dir: &Path,
    calyx_document_id: &str,
    bytes: &[u8],
) -> Result<WorldAsterReadback, EngineError> {
    let vault = open_aster(dir)?;
    let column = PlainColumn::new(&vault, WORLD_ASTER_COLLECTION)
        .map_err(|error| world_store_error("aster.column", error))?;
    let row_key = row_key(calyx_document_id)?;
    let commit = column
        .put(&row_key, WORLD_ASTER_COLUMN, bytes)
        .map_err(|error| world_store_error("aster.put", error))?;
    let value = column
        .get(commit.seq, &row_key, WORLD_ASTER_COLUMN)
        .map_err(|error| world_store_error("aster.get", error))?
        .ok_or_else(|| {
            world_store_error(
                "aster.get",
                "world_record_json missing immediately after put",
            )
        })?;
    let raw = vault
        .scan_cf_at(commit.seq, ColumnFamily::Graph)
        .map_err(|error| world_store_error("aster.graph_scan", error))?;
    let cell_ok = raw
        .iter()
        .any(|(key, value)| key == &commit.cell_key && value.as_slice() == bytes);
    let index_ok = raw
        .iter()
        .any(|(key, value)| key == &commit.index_key && value.as_slice() == bytes);
    if !cell_ok || !index_ok {
        return invalid_world_creation(
            "aster.graph_cf",
            "Aster Graph CF did not contain both world row-major and column-major rows",
        );
    }
    Ok(WorldAsterReadback {
        bytes: value,
        seq: commit.seq,
        graph_rows: raw.len(),
        cell_key: hex_preview(&commit.cell_key),
        index_key: hex_preview(&commit.index_key),
    })
}

fn open_aster(dir: &Path) -> Result<AsterVault<SystemClock>, EngineError> {
    let vault_id = WORLD_VAULT_ID
        .parse::<VaultId>()
        .map_err(|error| world_store_error("aster.vault_id", error))?;
    AsterVault::open(
        dir,
        vault_id,
        WORLD_VAULT_PURPOSE.to_vec(),
        Default::default(),
    )
    .map_err(|error| world_store_error("aster.open", error))
}

fn row_key(calyx_document_id: &str) -> Result<Vec<u8>, EngineError> {
    if calyx_document_id.trim().is_empty() {
        return invalid_world_creation("aster.row", "calyx_document_id must be non-empty");
    }
    Ok(format!("{WORLD_ASTER_ROW_PREFIX}{calyx_document_id}").into_bytes())
}

fn write_state_file(path: &Path, bytes: &[u8]) -> Result<(), EngineError> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| {
            world_store_error(
                "state.mkdir",
                format!("create {}: {error}", parent.display()),
            )
        })?;
    }
    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, bytes).map_err(|error| {
        world_store_error(
            "state.write_tmp",
            format!("write {}: {error}", tmp_path.display()),
        )
    })?;
    if path.exists() {
        fs::remove_file(path).map_err(|error| {
            world_store_error(
                "state.replace",
                format!("remove {}: {error}", path.display()),
            )
        })?;
    }
    fs::rename(&tmp_path, path).map_err(|error| {
        world_store_error(
            "state.rename",
            format!(
                "rename {} -> {}: {error}",
                tmp_path.display(),
                path.display()
            ),
        )
    })
}

fn verify_json_mirror(path: &Path, expected: &[u8]) -> Result<(), EngineError> {
    let bytes = fs::read(path).map_err(|error| {
        world_store_error(
            "state.readback",
            format!("read {}: {error}", path.display()),
        )
    })?;
    if bytes != expected {
        return invalid_world_creation(
            "state.readback",
            format!("{} does not match serialized world record", path.display()),
        );
    }
    Ok(())
}

fn env_path(name: &str, default: PathBuf) -> Result<PathBuf, EngineError> {
    match env::var(name) {
        Ok(value) if value.trim().is_empty() => {
            invalid_world_creation("path.env", format!("{name} is empty"))
        }
        Ok(value) => Ok(absolute_or_workspace_relative(PathBuf::from(value))),
        Err(env::VarError::NotPresent) => Ok(default),
        Err(error) => invalid_world_creation("path.env", format!("{name}: {error}")),
    }
}

fn absolute_or_workspace_relative(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        workspace_root().join(path)
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("litd-editor must live under the workspace crates directory")
        .to_path_buf()
}

fn world_store_error(field: impl Into<String>, reason: impl ToString) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.world_creation.{}", field.into()),
        reason: reason.to_string(),
    }
}

fn hex_preview(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take(18)
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join("")
}
