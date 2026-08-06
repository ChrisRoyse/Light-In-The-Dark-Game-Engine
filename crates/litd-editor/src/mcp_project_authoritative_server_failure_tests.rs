use super::*;

#[cfg(feature = "full-tests")]
#[test]
fn issue1904_host_resolution_failure_retains_package_and_failed_operation() {
    let paths =
        prepare_multiplayer_fixture_for_issue("issue1038_authoritative_server", "failure_recovery");
    let content_address = content_address(&paths);
    let mut host_args = host_lobby_args_with_endpoint(
        &paths,
        &content_address,
        "host-does-not-exist.invalid",
        "lan",
    );
    host_args["request_id"] = json!("issue1904-host-failure-lobby");
    host_args["lobby_id"] = json!("lobby.issue1904.failure");
    host_args["endpoint"]["path"] = json!("/lobby/lobby.issue1904.failure");
    call_mcp_project_tool(MULTIPLAYER_SESSION_TOOL, host_args).unwrap();

    let before = read_multiplayer_session_state(&paths.multiplayer_state_path).unwrap();
    let lobby = before.state.lobbies.last().unwrap();
    let package_bytes = fs::read(&lobby.installed_package_path).unwrap();
    let package_sha256 = sha256_hex(&package_bytes);
    let start_error = call_mcp_project_tool(
        MULTIPLAYER_SESSION_TOOL,
        start_server_args_with_endpoint(
            &paths,
            "server.issue1904.failure",
            "lobby.issue1904.failure",
            "host-does-not-exist.invalid",
            "lan",
        ),
    )
    .unwrap_err()
    .to_string();
    let after = read_multiplayer_session_state(&paths.multiplayer_state_path).unwrap();
    let operation = after
        .state
        .operations
        .iter()
        .find(|operation| operation.operation_id == "issue1038-start-server.issue1904.failure")
        .unwrap();

    assert_eq!(before.state.lobby_count, 2);
    assert_eq!(after.state.lobby_count, 2);
    assert_eq!(after.state.server_count, 0);
    assert_eq!(operation.status, "failed");
    assert!(operation.error.as_deref().unwrap().contains("listener"));
    assert!(start_error.contains("listener"));
    assert_eq!(
        sha256_hex(&fs::read(&lobby.installed_package_path).unwrap()),
        package_sha256
    );
    assert_eq!(after.state.lobbies[0].package_sha256, package_sha256);
    assert!(after.state.lobbies[0].runtime_lock_verified);
}
