use std::{fs, path::Path};

use litd_engine::EngineError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::history::stable_fingerprint;

use super::{
    HeadlessPlaytestRecord, LitdGamePackageRecord, LitdWorldProject, ProjectLifecycleRecord,
    mcp_project_tools_validation::{validate_path, validate_project_file, validate_project_state},
};

pub const MCP_PROJECT_STATE_SCHEMA: &str = "litd.mcp.project_tools.state.v1";
pub const MCP_PROJECT_LEDGER_SCHEMA: &str = "litd.mcp.project_tools.ledger.v1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpProjectState {
    pub schema: String,
    pub issue: u32,
    pub state_id: String,
    pub source_of_truth: String,
    pub update_count: u64,
    pub projects: Vec<ProjectLifecycleRecord>,
    pub playtests: Vec<HeadlessPlaytestRecord>,
    pub packages: Vec<LitdGamePackageRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpProjectStateReadback {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub state_fingerprint: String,
    pub state: McpProjectState,
    pub project_count: usize,
    pub playtest_count: usize,
    pub package_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpProjectToolLedger {
    pub schema: String,
    pub issue: u32,
    pub ledger_id: String,
    pub source_of_truth: String,
    pub record_count: usize,
    pub records: Vec<McpProjectToolRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpProjectToolRecord {
    pub request_id: String,
    pub requested_by: String,
    pub tool_name: String,
    pub operation_id: String,
    pub state_path: String,
    pub state_sha256: String,
    pub state_bytes: u64,
    pub action_summary: String,
    pub affected_ids: Vec<String>,
    pub project_count: usize,
    pub playtest_count: usize,
    pub package_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpProjectToolLedgerReadback {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub ledger: McpProjectToolLedger,
}

impl McpProjectState {
    pub fn new(state_id: impl Into<String>) -> Result<Self, EngineError> {
        let state = Self {
            schema: MCP_PROJECT_STATE_SCHEMA.to_string(),
            issue: 926,
            state_id: state_id.into(),
            source_of_truth: "MCP project/playtest/package state JSON".to_string(),
            update_count: 0,
            projects: Vec::new(),
            playtests: Vec::new(),
            packages: Vec::new(),
        };
        validate_mcp_project_state(&state)?;
        Ok(state)
    }
}

pub fn load_or_create_mcp_project_state(
    path: impl AsRef<Path>,
    state_id: impl Into<String>,
) -> Result<McpProjectState, EngineError> {
    let path = path.as_ref();
    validate_path("state_path", path)?;
    let state_id = state_id.into();
    if path.exists() {
        let state = read_mcp_project_state(path)?.state;
        if state.state_id != state_id {
            return Err(store_error("state_id", "state_id mismatch"));
        }
        Ok(state)
    } else {
        McpProjectState::new(state_id)
    }
}

pub fn write_mcp_project_state(
    path: impl AsRef<Path>,
    state: &McpProjectState,
) -> Result<McpProjectStateReadback, EngineError> {
    validate_mcp_project_state(state)?;
    let path = path.as_ref();
    validate_path("state_path", path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| store_error("state.parent", error))?;
    }
    let bytes =
        serde_json::to_vec_pretty(state).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-project-state-json",
            reason: format!("serialize project state: {error}"),
        })?;
    fs::write(path, &bytes).map_err(|error| store_error("state.write", error))?;
    let readback = read_mcp_project_state(path)?;
    if readback.state != *state {
        return Err(store_error("state.readback", "state readback mismatch"));
    }
    Ok(readback)
}

pub fn read_mcp_project_state(
    path: impl AsRef<Path>,
) -> Result<McpProjectStateReadback, EngineError> {
    let path = path.as_ref();
    validate_path("state_path", path)?;
    let bytes = fs::read(path).map_err(|error| store_error("state.read", error))?;
    let state: McpProjectState =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-project-state-json",
            reason: format!("parse project state {}: {error}", path.display()),
        })?;
    readback_from_state(path, bytes.len() as u64, sha256_hex(&bytes), state)
}

pub fn write_litdworld_project(
    path: impl AsRef<Path>,
    project: &LitdWorldProject,
) -> Result<LitdWorldProject, EngineError> {
    validate_project_file(project)?;
    let path = path.as_ref();
    validate_path("project_path", path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| store_error("project.parent", error))?;
    }
    let bytes =
        serde_json::to_vec_pretty(project).map_err(|error| EngineError::SerializationFailed {
            format: "litdworld-json",
            reason: format!("serialize litdworld project: {error}"),
        })?;
    let tmp_path = path.with_extension("litdworld.json.tmp");
    fs::write(&tmp_path, &bytes).map_err(|error| store_error("project.write_tmp", error))?;
    if path.exists() {
        fs::remove_file(path).map_err(|error| store_error("project.replace", error))?;
    }
    fs::rename(&tmp_path, path).map_err(|error| store_error("project.rename", error))?;
    let readback = read_litdworld_project(path)?;
    if readback != *project {
        return Err(store_error("project.readback", "project readback mismatch"));
    }
    Ok(readback)
}

pub fn read_litdworld_project(path: impl AsRef<Path>) -> Result<LitdWorldProject, EngineError> {
    let path = path.as_ref();
    validate_path("project_path", path)?;
    let bytes = fs::read(path).map_err(|error| store_error("project.read", error))?;
    let project: LitdWorldProject =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "litdworld-json",
            reason: format!("parse project {}: {error}", path.display()),
        })?;
    validate_project_file(&project)?;
    Ok(project)
}

pub fn write_mcp_project_tool_ledger(
    path: impl AsRef<Path>,
    ledger_id: impl Into<String>,
    record: McpProjectToolRecord,
) -> Result<McpProjectToolLedgerReadback, EngineError> {
    let ledger = McpProjectToolLedger {
        schema: MCP_PROJECT_LEDGER_SCHEMA.to_string(),
        issue: 926,
        ledger_id: ledger_id.into(),
        source_of_truth: "MCP project tool ledger JSON + project state JSON".to_string(),
        record_count: 1,
        records: vec![record],
    };
    validate_mcp_project_tool_ledger(&ledger)?;
    let path = path.as_ref();
    validate_path("ledger_path", path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| store_error("ledger.parent", error))?;
    }
    let bytes =
        serde_json::to_vec_pretty(&ledger).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-project-ledger-json",
            reason: format!("serialize project ledger: {error}"),
        })?;
    fs::write(path, &bytes).map_err(|error| store_error("ledger.write", error))?;
    let readback = read_mcp_project_tool_ledger(path)?;
    if readback.ledger != ledger {
        return Err(store_error("ledger.readback", "ledger readback mismatch"));
    }
    Ok(readback)
}

pub fn read_mcp_project_tool_ledger(
    path: impl AsRef<Path>,
) -> Result<McpProjectToolLedgerReadback, EngineError> {
    let path = path.as_ref();
    validate_path("ledger_path", path)?;
    let bytes = fs::read(path).map_err(|error| store_error("ledger.read", error))?;
    let ledger: McpProjectToolLedger =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-project-ledger-json",
            reason: format!("parse project ledger {}: {error}", path.display()),
        })?;
    validate_mcp_project_tool_ledger(&ledger)?;
    Ok(McpProjectToolLedgerReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        ledger,
    })
}

pub fn validate_mcp_project_state(state: &McpProjectState) -> Result<(), EngineError> {
    if state.schema != MCP_PROJECT_STATE_SCHEMA
        || state.issue != 926
        || state.state_id.trim().is_empty()
        || state.source_of_truth.trim().is_empty()
    {
        return Err(store_error(
            "state",
            "schema, issue, and identity are invalid",
        ));
    }
    validate_project_state(state)
}

pub fn validate_mcp_project_tool_ledger(ledger: &McpProjectToolLedger) -> Result<(), EngineError> {
    if ledger.schema != MCP_PROJECT_LEDGER_SCHEMA
        || ledger.issue != 926
        || ledger.ledger_id.trim().is_empty()
        || ledger.record_count != ledger.records.len()
        || ledger.records.is_empty()
    {
        return Err(store_error(
            "ledger",
            "schema, issue, and count are invalid",
        ));
    }
    for record in &ledger.records {
        if record.request_id.trim().is_empty()
            || record.requested_by.trim().is_empty()
            || record.state_sha256.len() != 64
            || record.state_bytes == 0
            || record.affected_ids.is_empty()
        {
            return Err(store_error("record", "required record fields are invalid"));
        }
    }
    Ok(())
}

fn readback_from_state(
    path: &Path,
    bytes: u64,
    sha256: String,
    state: McpProjectState,
) -> Result<McpProjectStateReadback, EngineError> {
    validate_mcp_project_state(&state)?;
    let state_fingerprint = stable_fingerprint(&state)?;
    Ok(McpProjectStateReadback {
        path: path.display().to_string(),
        bytes,
        sha256,
        state_fingerprint,
        project_count: state.projects.len(),
        playtest_count: state.playtests.len(),
        package_count: state.packages.len(),
        state,
    })
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn store_error(field: impl Into<String>, reason: impl std::fmt::Display) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.mcp_project_tools.store.{}", field.into()),
        reason: reason.to_string(),
    }
}
