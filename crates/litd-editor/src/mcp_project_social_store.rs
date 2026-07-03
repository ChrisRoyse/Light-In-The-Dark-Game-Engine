use std::{fs, path::Path};

use litd_engine::EngineError;

use super::super::mcp_project_tools_store::sha256_hex;
use super::super::mcp_project_tools_validation::validate_path;
use super::mcp_project_social_types::{
    SOCIAL_GRAPH_STATE_SCHEMA, SocialGraphState, SocialGraphStateReadback,
};
use super::mcp_project_social_validation::{social_error, validate_social_state};

pub fn load_or_create_social_graph_state(
    path: impl AsRef<Path>,
    state_id: &str,
    multiplayer_state_path: &str,
) -> Result<SocialGraphState, EngineError> {
    let path = path.as_ref();
    validate_path("social_state_path", path)?;
    if path.exists() {
        let state = read_social_graph_state(path)?.state;
        if state.state_id != state_id || state.multiplayer_state_path != multiplayer_state_path {
            return Err(social_error(
                "state.identity",
                "social state identity or multiplayer source path mismatch",
            ));
        }
        Ok(state)
    } else {
        let state = SocialGraphState {
            schema: SOCIAL_GRAPH_STATE_SCHEMA.to_string(),
            issue: 1039,
            state_id: state_id.to_string(),
            source_of_truth:
                "Local accounts, profiles, friends, presence, invites, and join connections JSON"
                    .to_string(),
            multiplayer_state_path: multiplayer_state_path.to_string(),
            account_count: 0,
            profile_count: 0,
            friendship_count: 0,
            presence_count: 0,
            invite_count: 0,
            connection_count: 0,
            accounts: Vec::new(),
            profiles: Vec::new(),
            friendships: Vec::new(),
            presences: Vec::new(),
            invites: Vec::new(),
            join_connections: Vec::new(),
        };
        validate_social_state(&state)?;
        Ok(state)
    }
}

pub fn read_social_graph_state(
    path: impl AsRef<Path>,
) -> Result<SocialGraphStateReadback, EngineError> {
    let path = path.as_ref();
    validate_path("social_state_path", path)?;
    let bytes = fs::read(path)
        .map_err(|error| social_error("state.read", format!("read {}: {error}", path.display())))?;
    let state: SocialGraphState =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "litd-social-graph-state-json",
            reason: format!("parse social graph state {}: {error}", path.display()),
        })?;
    validate_social_state(&state)?;
    Ok(SocialGraphStateReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        state,
    })
}

pub fn write_social_graph_state(
    path: impl AsRef<Path>,
    state: &SocialGraphState,
) -> Result<SocialGraphStateReadback, EngineError> {
    validate_social_state(state)?;
    let path = path.as_ref();
    validate_path("social_state_path", path)?;
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| {
            social_error(
                "state.parent",
                format!("create {}: {error}", parent.display()),
            )
        })?;
    }
    let bytes =
        serde_json::to_vec_pretty(state).map_err(|error| EngineError::SerializationFailed {
            format: "litd-social-graph-state-json",
            reason: format!("serialize social graph state: {error}"),
        })?;
    let tmp_path = path.with_extension("social-graph-state.json.tmp");
    fs::write(&tmp_path, &bytes).map_err(|error| {
        social_error(
            "state.write_tmp",
            format!("write {}: {error}", tmp_path.display()),
        )
    })?;
    let persisted = fs::read(&tmp_path).map_err(|error| {
        social_error(
            "state.temp_readback",
            format!("read {}: {error}", tmp_path.display()),
        )
    })?;
    if persisted != bytes {
        return Err(social_error(
            "state.temp_readback",
            "social state temp bytes changed",
        ));
    }
    if path.exists() {
        fs::remove_file(path).map_err(|error| {
            social_error(
                "state.replace",
                format!("remove {}: {error}", path.display()),
            )
        })?;
    }
    fs::rename(&tmp_path, path).map_err(|error| {
        social_error(
            "state.rename",
            format!(
                "rename {} -> {}: {error}",
                tmp_path.display(),
                path.display()
            ),
        )
    })?;
    let readback = read_social_graph_state(path)?;
    if readback.state != *state {
        return Err(social_error(
            "state.readback",
            "social state readback mismatch",
        ));
    }
    Ok(readback)
}
