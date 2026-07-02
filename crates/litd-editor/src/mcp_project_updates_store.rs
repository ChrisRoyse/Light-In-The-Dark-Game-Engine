use std::{fs, path::Path};

use litd_engine::EngineError;

use super::super::mcp_project_tools_store::sha256_hex;
use super::super::mcp_project_tools_validation::validate_path;
use super::mcp_project_updates_types::{
    GAME_UPDATES_STATE_SCHEMA, GameUpdatesState, GameUpdatesStateReadback,
};
use super::mcp_project_updates_validation::{update_error, validate_update_state};

pub fn load_or_create_game_updates_state(
    path: impl AsRef<Path>,
    state_id: &str,
    catalog_path: &str,
    install_manifest_path: &str,
    social_state_path: &str,
) -> Result<GameUpdatesState, EngineError> {
    let path = path.as_ref();
    validate_path("updates_state_path", path)?;
    if path.exists() {
        let state = read_game_updates_state(path)?.state;
        if state.state_id != state_id
            || state.catalog_path != catalog_path
            || state.install_manifest_path != install_manifest_path
            || state.social_state_path != social_state_path
        {
            return Err(update_error(
                "state.identity",
                "game updates state identity or source path mismatch",
            ));
        }
        Ok(state)
    } else {
        let state = GameUpdatesState {
            schema: GAME_UPDATES_STATE_SCHEMA.to_string(),
            issue: 1162,
            state_id: state_id.to_string(),
            source_of_truth:
                "Local game update releases, compatibility evaluations, and notifications JSON"
                    .to_string(),
            catalog_path: catalog_path.to_string(),
            install_manifest_path: install_manifest_path.to_string(),
            social_state_path: social_state_path.to_string(),
            channel_count: 0,
            release_count: 0,
            compatibility_count: 0,
            notification_count: 0,
            channels: Vec::new(),
            releases: Vec::new(),
            compatibilities: Vec::new(),
            notifications: Vec::new(),
        };
        validate_update_state(&state)?;
        Ok(state)
    }
}

pub fn read_game_updates_state(
    path: impl AsRef<Path>,
) -> Result<GameUpdatesStateReadback, EngineError> {
    let path = path.as_ref();
    validate_path("updates_state_path", path)?;
    let bytes = fs::read(path)
        .map_err(|error| update_error("state.read", format!("read {}: {error}", path.display())))?;
    let state: GameUpdatesState =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "litd-game-updates-state-json",
            reason: format!("parse game updates state {}: {error}", path.display()),
        })?;
    validate_update_state(&state)?;
    Ok(GameUpdatesStateReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        state,
    })
}

pub fn write_game_updates_state(
    path: impl AsRef<Path>,
    state: &GameUpdatesState,
) -> Result<GameUpdatesStateReadback, EngineError> {
    validate_update_state(state)?;
    let path = path.as_ref();
    validate_path("updates_state_path", path)?;
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| {
            update_error(
                "state.parent",
                format!("create {}: {error}", parent.display()),
            )
        })?;
    }
    let bytes =
        serde_json::to_vec_pretty(state).map_err(|error| EngineError::SerializationFailed {
            format: "litd-game-updates-state-json",
            reason: format!("serialize game updates state: {error}"),
        })?;
    let tmp_path = path.with_extension("game-updates-state.json.tmp");
    fs::write(&tmp_path, &bytes).map_err(|error| {
        update_error(
            "state.write_tmp",
            format!("write {}: {error}", tmp_path.display()),
        )
    })?;
    let persisted = fs::read(&tmp_path).map_err(|error| {
        update_error(
            "state.temp_readback",
            format!("read {}: {error}", tmp_path.display()),
        )
    })?;
    if persisted != bytes {
        return Err(update_error(
            "state.temp_readback",
            "game updates state temp bytes changed",
        ));
    }
    if path.exists() {
        fs::remove_file(path).map_err(|error| {
            update_error(
                "state.replace",
                format!("remove {}: {error}", path.display()),
            )
        })?;
    }
    fs::rename(&tmp_path, path).map_err(|error| {
        update_error(
            "state.rename",
            format!(
                "rename {} -> {}: {error}",
                tmp_path.display(),
                path.display()
            ),
        )
    })?;
    let readback = read_game_updates_state(path)?;
    if readback.state != *state {
        return Err(update_error(
            "state.readback",
            "game updates state readback mismatch",
        ));
    }
    Ok(readback)
}
