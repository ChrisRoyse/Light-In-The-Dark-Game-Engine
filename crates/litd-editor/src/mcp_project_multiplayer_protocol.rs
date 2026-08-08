use std::{
    io::{ErrorKind, Read, Write},
    net::{TcpStream, ToSocketAddrs},
};

use litd_engine::EngineError;

use super::mcp_project_multiplayer_validation::{multiplayer_error, validate_id};

pub(super) const HOST_PROTOCOL: &[u8] = b"LITD-MULTIPLAYER/1 READY\n";
const JOIN_ACK_STATUS: &str = "accepted";

pub(super) fn request_host_join(
    endpoint: &super::mcp_project_multiplayer_types::MultiplayerEndpoint,
    project_id: &str,
    package_id: &str,
    player_id: &str,
) -> Result<String, EngineError> {
    let address = resolve_host_address(endpoint)?;
    let mut stream = TcpStream::connect_timeout(&address, std::time::Duration::from_secs(2))
        .map_err(|error| multiplayer_error("server.join.connect", error.to_string()))?;
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(2)))
        .map_err(|error| multiplayer_error("server.join.read_timeout", error.to_string()))?;
    stream
        .set_write_timeout(Some(std::time::Duration::from_secs(2)))
        .map_err(|error| multiplayer_error("server.join.write_timeout", error.to_string()))?;
    read_host_readiness(&mut stream, project_id, package_id)?;
    let request =
        format!("JOIN project_id={project_id} package_id={package_id} player_id={player_id}\n");
    stream
        .write_all(request.as_bytes())
        .map_err(|error| multiplayer_error("server.join.request", error.to_string()))?;
    let ack = read_protocol_line(&mut stream)
        .map_err(|error| multiplayer_error("server.join.ack_read", error.to_string()))?
        .ok_or_else(|| multiplayer_error("server.join.ack_read", "host closed before join ack"))?;
    let ack = String::from_utf8(ack)
        .map_err(|error| multiplayer_error("server.join.ack_protocol", error.to_string()))?;
    let expected = format!(
        "JOIN_ACK project_id={project_id} package_id={package_id} player_id={player_id} status={JOIN_ACK_STATUS}\n"
    );
    if ack != expected {
        return Err(multiplayer_error(
            "server.join.ack_identity",
            format!("host returned unexpected package-bound join ack: {ack:?}"),
        ));
    }
    Ok(ack)
}

pub(super) fn read_host_readiness(
    stream: &mut TcpStream,
    project_id: &str,
    package_id: &str,
) -> Result<(), EngineError> {
    let mut response = vec![0; HOST_PROTOCOL.len()];
    stream
        .read_exact(&mut response)
        .map_err(|error| multiplayer_error("server.listener.probe.read", error.to_string()))?;
    if response != HOST_PROTOCOL {
        return Err(multiplayer_error(
            "server.listener.probe.protocol",
            "listener readiness response did not match the LitD host protocol",
        ));
    }
    if !project_id.is_empty() && !package_id.is_empty() {
        let package_response = read_protocol_line(stream)
            .map_err(|error| {
                multiplayer_error("server.listener.probe.package_read", error.to_string())
            })?
            .ok_or_else(|| {
                multiplayer_error(
                    "server.listener.probe.package_read",
                    "host closed before package identity",
                )
            })?;
        let expected = format!("PACKAGE project_id={project_id} package_id={package_id}\n");
        if package_response != expected.as_bytes() {
            return Err(multiplayer_error(
                "server.listener.probe.package_identity",
                "listener readiness package identity did not match the intended host package",
            ));
        }
        let listener_response = read_protocol_line(stream)
            .map_err(|error| {
                multiplayer_error("server.listener.probe.listener_read", error.to_string())
            })?
            .ok_or_else(|| {
                multiplayer_error(
                    "server.listener.probe.listener_read",
                    "host closed before listener readiness details",
                )
            })?;
        validate_listener_readiness(&listener_response)?;
    }
    Ok(())
}

pub(super) fn handle_host_connection(
    mut stream: TcpStream,
    package_handshake: &str,
    bound_endpoint: &str,
    server_id: &str,
) -> Result<(), EngineError> {
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(2)))
        .map_err(|error| multiplayer_error("server.connection.read_timeout", error.to_string()))?;
    stream
        .write_all(HOST_PROTOCOL)
        .map_err(|error| multiplayer_error("server.connection.protocol", error.to_string()))?;
    stream
        .write_all(package_handshake.as_bytes())
        .map_err(|error| multiplayer_error("server.connection.package", error.to_string()))?;
    let listener_readiness =
        format!("LISTENER bound_endpoint={bound_endpoint} accepting_connections=true\n");
    stream
        .write_all(listener_readiness.as_bytes())
        .map_err(|error| multiplayer_error("server.connection.listener", error.to_string()))?;
    let Some(request) = read_protocol_line(&mut stream)
        .map_err(|error| multiplayer_error("server.connection.request", error.to_string()))?
    else {
        return Ok(());
    };
    let request = String::from_utf8(request)
        .map_err(|error| multiplayer_error("server.connection.request", error.to_string()))?;
    let Some((project_id, package_id, player_id)) = parse_join_request(&request) else {
        let _ = stream.write_all(b"JOIN_NACK reason=invalid_request\n");
        return Err(multiplayer_error(
            "server.connection.request",
            "join request did not match the package-bound protocol",
        ));
    };
    validate_id("server.connection.player_id", player_id)?;
    let Some((expected_project_id, expected_package_id)) =
        parse_package_handshake(package_handshake)
    else {
        return Err(multiplayer_error(
            "server.connection.package",
            "listener package handshake was not internally valid",
        ));
    };
    if project_id != expected_project_id || package_id != expected_package_id {
        let _ = stream.write_all(b"JOIN_NACK reason=package_identity_mismatch\n");
        return Err(multiplayer_error(
            "server.connection.identity",
            "join request project/package identity did not match the listener",
        ));
    }
    let ack = format!(
        "JOIN_ACK project_id={project_id} package_id={package_id} player_id={player_id} status={JOIN_ACK_STATUS}\n"
    );
    stream
        .write_all(ack.as_bytes())
        .map_err(|error| multiplayer_error("server.connection.ack", error.to_string()))?;
    tracing::info!(
        server_id,
        project_id,
        package_id,
        player_id,
        code = "LITD-MULTIPLAYER-JOIN-ACK",
        "package-bound multiplayer member request acknowledged"
    );
    Ok(())
}

fn resolve_host_address(
    endpoint: &super::mcp_project_multiplayer_types::MultiplayerEndpoint,
) -> Result<std::net::SocketAddr, EngineError> {
    (endpoint.host.as_str(), endpoint.port)
        .to_socket_addrs()
        .map_err(|error| multiplayer_error("server.listener.resolve", error.to_string()))?
        .next()
        .ok_or_else(|| {
            multiplayer_error("server.listener.resolve", "endpoint resolved to no address")
        })
}

fn read_protocol_line(stream: &mut TcpStream) -> std::io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    let mut byte = [0_u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) => return Ok(None),
            Ok(_) => {
                line.push(byte[0]);
                if byte[0] == b'\n' {
                    return Ok(Some(line));
                }
                if line.len() > 512 {
                    return Err(std::io::Error::new(
                        ErrorKind::InvalidData,
                        "protocol line exceeded 512 bytes",
                    ));
                }
            }
            Err(error) if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        }
    }
}

fn parse_join_request(request: &str) -> Option<(&str, &str, &str)> {
    let body = request.strip_suffix('\n')?;
    let mut fields = body.split(' ');
    if fields.next()? != "JOIN" {
        return None;
    }
    let project_id = fields.next()?.strip_prefix("project_id=")?;
    let package_id = fields.next()?.strip_prefix("package_id=")?;
    let player_id = fields.next()?.strip_prefix("player_id=")?;
    if fields.next().is_some()
        || project_id.is_empty()
        || package_id.is_empty()
        || player_id.is_empty()
    {
        return None;
    }
    Some((project_id, package_id, player_id))
}

fn parse_package_handshake(handshake: &str) -> Option<(&str, &str)> {
    let body = handshake
        .strip_prefix("PACKAGE project_id=")?
        .strip_suffix('\n')?;
    let (project_id, package_id) = body.split_once(" package_id=")?;
    if project_id.is_empty() || package_id.is_empty() {
        return None;
    }
    Some((project_id, package_id))
}

fn validate_listener_readiness(response: &[u8]) -> Result<(), EngineError> {
    let response = std::str::from_utf8(response)
        .map_err(|error| multiplayer_error("server.listener.probe.listener_protocol", error))?;
    let body = response
        .strip_prefix("LISTENER bound_endpoint=")
        .and_then(|body| body.strip_suffix(" accepting_connections=true\n"))
        .ok_or_else(|| {
            multiplayer_error(
                "server.listener.probe.listener_protocol",
                "listener readiness response did not prove an accepting bound endpoint",
            )
        })?;
    if body.trim().is_empty() {
        return Err(multiplayer_error(
            "server.listener.probe.listener_protocol",
            "listener readiness response contained an empty bound endpoint",
        ));
    }
    Ok(())
}
