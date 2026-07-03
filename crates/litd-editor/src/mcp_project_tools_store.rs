use litd_hash::sha256_hex;
use std::{fs, path::Path};

use litd_engine::EngineError;
use serde::{Deserialize, Serialize};

use crate::history::stable_fingerprint;

use super::{
    EcosystemPublishCatalog, HeadlessPlaytestRecord, LitdGamePackageRecord, LitdWorldProject,
    ProjectLifecycleRecord, PublishedGameRecord,
    mcp_project_tools_litdworld_archive::{inspect_litdworld_archive, write_litdworld_archive},
    mcp_project_tools_validation::{validate_path, validate_project_file, validate_project_state},
};

pub const MCP_PROJECT_STATE_SCHEMA: &str = "litd.mcp.project_tools.state.v1";
pub const MCP_PROJECT_LEDGER_SCHEMA: &str = "litd.mcp.project_tools.ledger.v1";
pub const ECOSYSTEM_PUBLISH_CATALOG_SCHEMA: &str = "litd.ecosystem.publish_catalog.v1";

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
    #[serde(default)]
    pub published_games: Vec<PublishedGameRecord>,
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
    #[serde(default)]
    pub published_count: usize,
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
    #[serde(default)]
    pub published_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpProjectToolLedgerReadback {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub ledger: McpProjectToolLedger,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EcosystemPublishCatalogReadback {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub catalog: EcosystemPublishCatalog,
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
            published_games: Vec::new(),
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
    if is_litdworld_json_path(path) {
        let bytes = serde_json::to_vec_pretty(project).map_err(|error| {
            EngineError::SerializationFailed {
                format: "litdworld-json",
                reason: format!("serialize litdworld project: {error}"),
            }
        })?;
        let tmp_path = path.with_extension("litdworld.json.tmp");
        fs::write(&tmp_path, &bytes).map_err(|error| store_error("project.write_tmp", error))?;
        if path.exists() {
            fs::remove_file(path).map_err(|error| store_error("project.replace", error))?;
        }
        fs::rename(&tmp_path, path).map_err(|error| store_error("project.rename", error))?;
    } else {
        write_litdworld_archive(path, project)?;
    }
    let readback = read_litdworld_project(path)?;
    if readback != *project {
        return Err(store_error("project.readback", "project readback mismatch"));
    }
    Ok(readback)
}

pub fn read_litdworld_project(path: impl AsRef<Path>) -> Result<LitdWorldProject, EngineError> {
    let path = path.as_ref();
    validate_path("project_path", path)?;
    let project = if is_litdworld_json_path(path) {
        let bytes = fs::read(path).map_err(|error| store_error("project.read", error))?;
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "litdworld-json",
            reason: format!("parse project {}: {error}", path.display()),
        })?
    } else {
        inspect_litdworld_archive(path)?.project
    };
    validate_project_file(&project)?;
    Ok(project)
}

fn is_litdworld_json_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(".litdworld.json"))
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

pub fn load_or_create_publish_catalog(
    path: impl AsRef<Path>,
    catalog_id: impl Into<String>,
) -> Result<EcosystemPublishCatalog, EngineError> {
    let path = path.as_ref();
    validate_path("catalog_path", path)?;
    let catalog_id = catalog_id.into();
    if path.exists() {
        let catalog = read_publish_catalog(path)?.catalog;
        if catalog.catalog_id != catalog_id {
            return Err(store_error(
                "publish_catalog.catalog_id",
                "catalog_id mismatch",
            ));
        }
        Ok(catalog)
    } else {
        let catalog = EcosystemPublishCatalog {
            schema: ECOSYSTEM_PUBLISH_CATALOG_SCHEMA.to_string(),
            issue: 1156,
            catalog_id,
            source_of_truth: "Local LitD ecosystem publish catalog JSON".to_string(),
            entry_count: 0,
            entries: Vec::new(),
        };
        validate_publish_catalog(&catalog)?;
        Ok(catalog)
    }
}

pub fn write_publish_catalog(
    path: impl AsRef<Path>,
    catalog: &EcosystemPublishCatalog,
) -> Result<EcosystemPublishCatalogReadback, EngineError> {
    validate_publish_catalog(catalog)?;
    let path = path.as_ref();
    validate_path("catalog_path", path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| store_error("publish_catalog.parent", error))?;
    }
    let bytes =
        serde_json::to_vec_pretty(catalog).map_err(|error| EngineError::SerializationFailed {
            format: "litd-publish-catalog-json",
            reason: format!("serialize publish catalog: {error}"),
        })?;
    let tmp_path = path.with_extension("publish-catalog.json.tmp");
    fs::write(&tmp_path, &bytes)
        .map_err(|error| store_error("publish_catalog.write_tmp", error))?;
    if path.exists() {
        fs::remove_file(path).map_err(|error| store_error("publish_catalog.replace", error))?;
    }
    fs::rename(&tmp_path, path).map_err(|error| store_error("publish_catalog.rename", error))?;
    let readback = read_publish_catalog(path)?;
    if readback.catalog != *catalog {
        return Err(store_error(
            "publish_catalog.readback",
            "publish catalog readback mismatch",
        ));
    }
    Ok(readback)
}

pub fn read_publish_catalog(
    path: impl AsRef<Path>,
) -> Result<EcosystemPublishCatalogReadback, EngineError> {
    let path = path.as_ref();
    validate_path("catalog_path", path)?;
    let bytes = fs::read(path).map_err(|error| store_error("publish_catalog.read", error))?;
    let catalog: EcosystemPublishCatalog =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "litd-publish-catalog-json",
            reason: format!("parse publish catalog {}: {error}", path.display()),
        })?;
    validate_publish_catalog(&catalog)?;
    Ok(EcosystemPublishCatalogReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        catalog,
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
        published_count: state.published_games.len(),
        state,
    })
}

fn validate_publish_catalog(catalog: &EcosystemPublishCatalog) -> Result<(), EngineError> {
    if catalog.schema != ECOSYSTEM_PUBLISH_CATALOG_SCHEMA
        || catalog.issue != 1156
        || catalog.catalog_id.trim().is_empty()
        || catalog.source_of_truth != "Local LitD ecosystem publish catalog JSON"
        || catalog.entry_count != catalog.entries.len()
    {
        return Err(store_error(
            "publish_catalog",
            "schema, issue, identity, and count are invalid",
        ));
    }
    let mut publish_ids = std::collections::BTreeSet::new();
    let mut content_addresses = std::collections::BTreeSet::new();
    for entry in &catalog.entries {
        super::mcp_project_tools_validation::validate_published_record(entry)?;
        if !publish_ids.insert(entry.publish_id.as_str()) {
            return Err(store_error(
                "publish_catalog.entries",
                "duplicate publish_id",
            ));
        }
        if !content_addresses.insert(entry.content_address.as_str()) {
            return Err(store_error(
                "publish_catalog.entries",
                "duplicate content_address",
            ));
        }
    }
    Ok(())
}

fn store_error(field: impl Into<String>, reason: impl std::fmt::Display) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.mcp_project_tools.store.{}", field.into()),
        reason: reason.to_string(),
    }
}
