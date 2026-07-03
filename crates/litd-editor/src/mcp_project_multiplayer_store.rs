use std::{fs, path::Path};

use litd_engine::EngineError;

use super::super::mcp_project_tools_store::sha256_hex;
use super::super::mcp_project_tools_validation::validate_path;
use super::mcp_project_multiplayer_types::{
    MULTIPLAYER_SESSION_STATE_SCHEMA, MultiplayerSessionState, MultiplayerSessionStateReadback,
};
use super::mcp_project_multiplayer_validation::{multiplayer_error, validate_multiplayer_state};

pub fn load_or_create_multiplayer_session_state(
    path: impl AsRef<Path>,
    state_id: &str,
    hub_state_path: &str,
    install_manifest_path: &str,
) -> Result<MultiplayerSessionState, EngineError> {
    let path = path.as_ref();
    validate_path("multiplayer_state_path", path)?;
    if path.exists() {
        let state = read_multiplayer_session_state(path)?.state;
        if state.state_id != state_id
            || state.hub_state_path != hub_state_path
            || state.install_manifest_path != install_manifest_path
        {
            return Err(multiplayer_error(
                "state.identity",
                "multiplayer state identity or source paths mismatch",
            ));
        }
        Ok(state)
    } else {
        let state = MultiplayerSessionState {
            schema: MULTIPLAYER_SESSION_STATE_SCHEMA.to_string(),
            issue: 1038,
            state_id: state_id.to_string(),
            source_of_truth:
                "Local multiplayer lobbies, authoritative servers, parties, joins, and matchmaking tickets JSON"
                    .to_string(),
            hub_state_path: hub_state_path.to_string(),
            install_manifest_path: install_manifest_path.to_string(),
            lobby_count: 0,
            party_count: 0,
            join_count: 0,
            ticket_count: 0,
            server_count: 0,
            running_server_count: 0,
            lobbies: Vec::new(),
            servers: Vec::new(),
            parties: Vec::new(),
            joins: Vec::new(),
            tickets: Vec::new(),
        };
        validate_multiplayer_state(&state)?;
        Ok(state)
    }
}

pub fn read_multiplayer_session_state(
    path: impl AsRef<Path>,
) -> Result<MultiplayerSessionStateReadback, EngineError> {
    let path = path.as_ref();
    validate_path("multiplayer_state_path", path)?;
    let bytes = fs::read(path).map_err(|error| {
        multiplayer_error("state.read", format!("read {}: {error}", path.display()))
    })?;
    let state: MultiplayerSessionState =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "litd-multiplayer-session-state-json",
            reason: format!("parse multiplayer state {}: {error}", path.display()),
        })?;
    validate_multiplayer_state(&state)?;
    Ok(MultiplayerSessionStateReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        state,
    })
}

pub fn write_multiplayer_session_state(
    path: impl AsRef<Path>,
    state: &MultiplayerSessionState,
) -> Result<MultiplayerSessionStateReadback, EngineError> {
    validate_multiplayer_state(state)?;
    let path = path.as_ref();
    validate_path("multiplayer_state_path", path)?;
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| {
            multiplayer_error(
                "state.parent",
                format!("create {}: {error}", parent.display()),
            )
        })?;
    }
    let bytes =
        serde_json::to_vec_pretty(state).map_err(|error| EngineError::SerializationFailed {
            format: "litd-multiplayer-session-state-json",
            reason: format!("serialize multiplayer state: {error}"),
        })?;
    let tmp_path = path.with_extension("multiplayer-state.json.tmp");
    fs::write(&tmp_path, &bytes).map_err(|error| {
        multiplayer_error(
            "state.write_tmp",
            format!("write {}: {error}", tmp_path.display()),
        )
    })?;
    let persisted = fs::read(&tmp_path).map_err(|error| {
        multiplayer_error(
            "state.temp_readback",
            format!("read {}: {error}", tmp_path.display()),
        )
    })?;
    if persisted != bytes {
        return Err(multiplayer_error(
            "state.temp_readback",
            "multiplayer temp bytes changed",
        ));
    }
    if path.exists() {
        fs::remove_file(path).map_err(|error| {
            multiplayer_error(
                "state.replace",
                format!("remove {}: {error}", path.display()),
            )
        })?;
    }
    fs::rename(&tmp_path, path).map_err(|error| {
        multiplayer_error(
            "state.rename",
            format!(
                "rename {} -> {}: {error}",
                tmp_path.display(),
                path.display()
            ),
        )
    })?;
    let readback = read_multiplayer_session_state(path)?;
    if readback.state != *state {
        return Err(multiplayer_error(
            "state.readback",
            "multiplayer state readback mismatch",
        ));
    }
    Ok(readback)
}
