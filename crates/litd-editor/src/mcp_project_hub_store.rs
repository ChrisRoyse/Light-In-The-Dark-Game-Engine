use std::{fs, path::Path};

use litd_engine::EngineError;

use super::super::mcp_project_tools_store::sha256_hex;
use super::super::mcp_project_tools_validation::validate_path;
use super::mcp_project_hub_types::{
    HUB_LAUNCHER_STATE_SCHEMA, HubLauncherState, HubLauncherStateReadback,
};
use super::mcp_project_hub_validation::{hub_error, validate_hub_state};

pub fn read_hub_launcher_state(
    path: impl AsRef<Path>,
) -> Result<HubLauncherStateReadback, EngineError> {
    let path = path.as_ref();
    validate_path("hub_state_path", path)?;
    let bytes = fs::read(path)
        .map_err(|error| hub_error("state.read", format!("read {}: {error}", path.display())))?;
    let state: HubLauncherState =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "litd-hub-launcher-state-json",
            reason: format!("parse hub launcher state {}: {error}", path.display()),
        })?;
    validate_hub_state(&state)?;
    Ok(HubLauncherStateReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        state,
    })
}

pub fn write_hub_launcher_state(
    path: impl AsRef<Path>,
    state: &HubLauncherState,
) -> Result<HubLauncherStateReadback, EngineError> {
    validate_hub_state(state)?;
    let path = path.as_ref();
    validate_path("hub_state_path", path)?;
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| {
            hub_error(
                "state.parent",
                format!("create {}: {error}", parent.display()),
            )
        })?;
    }
    let bytes =
        serde_json::to_vec_pretty(state).map_err(|error| EngineError::SerializationFailed {
            format: "litd-hub-launcher-state-json",
            reason: format!("serialize hub launcher state: {error}"),
        })?;
    let tmp_path = path.with_extension("hub-launcher-state.json.tmp");
    fs::write(&tmp_path, &bytes).map_err(|error| {
        hub_error(
            "state.write_tmp",
            format!("write {}: {error}", tmp_path.display()),
        )
    })?;
    let persisted = fs::read(&tmp_path).map_err(|error| {
        hub_error(
            "state.temp_readback",
            format!("read {}: {error}", tmp_path.display()),
        )
    })?;
    if persisted != bytes {
        return Err(hub_error("state.temp_readback", "state temp bytes changed"));
    }
    if path.exists() {
        fs::remove_file(path).map_err(|error| {
            hub_error(
                "state.replace",
                format!("remove {}: {error}", path.display()),
            )
        })?;
    }
    fs::rename(&tmp_path, path).map_err(|error| {
        hub_error(
            "state.rename",
            format!(
                "rename {} -> {}: {error}",
                tmp_path.display(),
                path.display()
            ),
        )
    })?;
    let readback = read_hub_launcher_state(path)?;
    if readback.state != *state {
        return Err(hub_error("state.readback", "hub state readback mismatch"));
    }
    Ok(readback)
}

pub fn new_hub_launcher_state(
    hub_id: impl Into<String>,
    catalog_path: impl Into<String>,
    install_manifest_path: impl Into<String>,
) -> HubLauncherState {
    HubLauncherState {
        schema: HUB_LAUNCHER_STATE_SCHEMA.to_string(),
        issue: 1157,
        hub_id: hub_id.into(),
        source_of_truth: "Hub launcher state JSON + publish catalog + install manifest".to_string(),
        catalog_path: catalog_path.into(),
        install_manifest_path: install_manifest_path.into(),
        query: None,
        required_tags: Vec::new(),
        installed_only: false,
        sort: super::mcp_project_hub_types::HubSortMode::TitleAsc,
        result_count: 0,
        cards: Vec::new(),
        launch_count: 0,
        launches: Vec::new(),
    }
}
