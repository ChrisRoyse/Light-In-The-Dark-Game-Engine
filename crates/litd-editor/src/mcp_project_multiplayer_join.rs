use std::{fs, path::Path};

use litd_engine::{
    EngineError,
    game_package::{build_runtime_game_run_report, load_runtime_locked_package},
};
use litd_hash::sha256_hex;
use serde_json::{Value, json};

use super::{
    super::mcp_project_tools_validation::validate_path,
    add_members_to_lobby,
    mcp_project_multiplayer_types::{JoinRecord, MultiplayerSessionArgs, MultiplayerSessionState},
    mcp_project_multiplayer_validation::{multiplayer_error, validate_id},
    required, team_id,
};

pub(super) fn validate_join_args(args: &MultiplayerSessionArgs) -> Result<(), EngineError> {
    let package_path = args.joining_package_path.as_deref().ok_or_else(|| {
        multiplayer_error(
            "joining_package_path",
            "joining package path is required for join_lobby",
        )
    })?;
    validate_path("joining_package_path", Path::new(package_path))
}

pub(super) fn join_lobby(
    args: &MultiplayerSessionArgs,
    state: &mut MultiplayerSessionState,
) -> Result<Value, EngineError> {
    let lobby_id = required(args.lobby_id.as_deref(), "lobby_id")?;
    let player_id = required(args.player_id.as_deref(), "player_id")?;
    let joining_package_path =
        required(args.joining_package_path.as_deref(), "joining_package_path")?;
    let lobby_index = state
        .lobbies
        .iter()
        .position(|lobby| lobby.lobby_id == lobby_id)
        .ok_or_else(|| multiplayer_error("join.lobby_id", "lobby does not exist"))?;
    let join_id = format!("join.{lobby_id}.{player_id}");
    if state
        .joins
        .iter()
        .any(|existing| existing.join_id == join_id)
    {
        return Err(multiplayer_error(
            "join.join_id",
            "join record already exists",
        ));
    }

    let package_bytes = fs::read(joining_package_path).map_err(|error| {
        multiplayer_error(
            "join.package.read",
            format!("read {joining_package_path}: {error}"),
        )
    })?;
    let package_sha256 = sha256_hex(&package_bytes);
    let lobby = &state.lobbies[lobby_index];
    if package_sha256 != lobby.package_sha256 || package_bytes.len() != lobby.package_bytes {
        return Err(multiplayer_error(
            "join.package",
            "joining package bytes do not match the hosted lobby package",
        ));
    }
    let runtime = load_runtime_locked_package(
        Path::new(joining_package_path),
        "mcp.project.multiplayer.join",
    )?;
    let runtime_report = build_runtime_game_run_report(&runtime);
    if runtime_report.package_id != lobby.package_id
        || runtime_report.package_sha256 != lobby.package_sha256
        || !runtime_report.runtime_lock_verified
        || !runtime_report.playable_on_litd_runtime
    {
        return Err(multiplayer_error(
            "join.runtime_report",
            "joining runtime package readback does not match the hosted lobby package",
        ));
    }

    let join = JoinRecord {
        join_id,
        lobby_id: lobby_id.to_string(),
        player_id: player_id.to_string(),
        content_address: lobby.content_address.clone(),
        package_sha256,
        package_bytes: package_bytes.len(),
        runtime_lock_verified: runtime_report.runtime_lock_verified,
    };
    let lobby = &mut state.lobbies[lobby_index];
    add_members_to_lobby(lobby, &[player_id.to_string()], team_id(args, "team.guest"))?;
    state.joins.push(join.clone());
    Ok(json!({ "join": join, "lobby": lobby }))
}

pub(super) fn validate_join_record(record: &JoinRecord) -> Result<(), EngineError> {
    validate_id("join.join_id", &record.join_id)?;
    validate_id("join.lobby_id", &record.lobby_id)?;
    validate_id("join.player_id", &record.player_id)?;
    validate_id("join.content_address", &record.content_address)?;
    if record.package_sha256.len() != 64
        || record.package_bytes == 0
        || !record.runtime_lock_verified
    {
        return Err(multiplayer_error(
            "join.package",
            "package hash, byte length, and runtime lock proof are required",
        ));
    }
    Ok(())
}
