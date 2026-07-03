use std::{fs, path::Path};

use litd_engine::EngineError;

use super::super::mcp_project_tools_store::sha256_hex;
use super::super::mcp_project_tools_validation::validate_path;
use super::mcp_project_server_browser_types::{
    SERVER_BROWSER_STATE_SCHEMA, ServerBrowserState, ServerBrowserStateReadback,
};
use super::mcp_project_server_browser_validation::{
    server_browser_error, validate_server_browser_state,
};

pub fn load_or_create_server_browser_state(
    path: impl AsRef<Path>,
    state_id: &str,
    multiplayer_state_path: &str,
    moderation_state_path: &str,
    social_state_path: &str,
) -> Result<ServerBrowserState, EngineError> {
    let path = path.as_ref();
    validate_path("server_browser_state_path", path)?;
    if path.exists() {
        let state = read_server_browser_state(path)?.state;
        if state.state_id != state_id
            || state.multiplayer_state_path != multiplayer_state_path
            || state.moderation_state_path != moderation_state_path
            || state.social_state_path != social_state_path
        {
            return Err(server_browser_error(
                "state.identity",
                "server browser state identity or source paths mismatch",
            ));
        }
        Ok(state)
    } else {
        let state = ServerBrowserState {
            schema: SERVER_BROWSER_STATE_SCHEMA.to_string(),
            issue: 1042,
            state_id: state_id.to_string(),
            source_of_truth: "Local server browser listings and query results JSON".to_string(),
            multiplayer_state_path: multiplayer_state_path.to_string(),
            moderation_state_path: moderation_state_path.to_string(),
            social_state_path: social_state_path.to_string(),
            listing_count: 0,
            public_listing_count: 0,
            private_listing_count: 0,
            query_count: 0,
            listings: Vec::new(),
            queries: Vec::new(),
        };
        validate_server_browser_state(&state)?;
        Ok(state)
    }
}

pub fn read_server_browser_state(
    path: impl AsRef<Path>,
) -> Result<ServerBrowserStateReadback, EngineError> {
    let path = path.as_ref();
    validate_path("server_browser_state_path", path)?;
    let bytes = fs::read(path).map_err(|error| {
        server_browser_error("state.read", format!("read {}: {error}", path.display()))
    })?;
    let state: ServerBrowserState =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "litd-server-browser-state-json",
            reason: format!("parse server browser state {}: {error}", path.display()),
        })?;
    validate_server_browser_state(&state)?;
    Ok(ServerBrowserStateReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        state,
    })
}

pub fn write_server_browser_state(
    path: impl AsRef<Path>,
    state: &ServerBrowserState,
) -> Result<ServerBrowserStateReadback, EngineError> {
    validate_server_browser_state(state)?;
    let path = path.as_ref();
    validate_path("server_browser_state_path", path)?;
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| {
            server_browser_error(
                "state.parent",
                format!("create {}: {error}", parent.display()),
            )
        })?;
    }
    let bytes =
        serde_json::to_vec_pretty(state).map_err(|error| EngineError::SerializationFailed {
            format: "litd-server-browser-state-json",
            reason: format!("serialize server browser state: {error}"),
        })?;
    let tmp_path = path.with_extension("server-browser-state.json.tmp");
    fs::write(&tmp_path, &bytes).map_err(|error| {
        server_browser_error(
            "state.write_tmp",
            format!("write {}: {error}", tmp_path.display()),
        )
    })?;
    let persisted = fs::read(&tmp_path).map_err(|error| {
        server_browser_error(
            "state.temp_readback",
            format!("read {}: {error}", tmp_path.display()),
        )
    })?;
    if persisted != bytes {
        return Err(server_browser_error(
            "state.temp_readback",
            "server browser temp bytes changed",
        ));
    }
    if path.exists() {
        fs::remove_file(path).map_err(|error| {
            server_browser_error(
                "state.replace",
                format!("remove {}: {error}", path.display()),
            )
        })?;
    }
    fs::rename(&tmp_path, path).map_err(|error| {
        server_browser_error(
            "state.rename",
            format!(
                "rename {} -> {}: {error}",
                tmp_path.display(),
                path.display()
            ),
        )
    })?;
    let readback = read_server_browser_state(path)?;
    if readback.state != *state {
        return Err(server_browser_error(
            "state.readback",
            "server browser state readback mismatch",
        ));
    }
    Ok(readback)
}
