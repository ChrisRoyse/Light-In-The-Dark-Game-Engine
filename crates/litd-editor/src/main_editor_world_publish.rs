use std::{env, fs, path::PathBuf};

use litd_editor::mcp_project_tools::MultiplayerTransport;
use litd_editor::mcp_project_tools::{
    DELIVERY_LITDGAME_TOOL, HUB_LAUNCHER_TOOL, JoinConnectionMode, MULTIPLAYER_SESSION_TOOL,
    NEW_OPEN_SAVE_TOOL, PUBLISH_LITDGAME_TOOL, ProjectLifecycleAction, SOCIAL_GRAPH_TOOL,
    SocialGraphAction, call_mcp_project_tool, read_multiplayer_session_state, read_publish_catalog,
    read_social_graph_state,
};
use litd_editor::play::validate_document_playability;
use litd_engine::EngineError;
use litd_hash::sha256_hex;
use serde_json::json;

use super::*;

#[path = "main_editor_world_invite.rs"]
mod main_editor_world_invite;

const HOST_PORT: u16 = 37_891;
const MAX_PACKAGE_BYTES: usize = 64 * 1024 * 1024;
const TICK_RATE_HZ: u16 = 30;
const PROBE_TICKS: u64 = 3;
const HOST_ACCOUNT_ID: &str = "account.editor_host";
const HOST_PLAYER_ID: &str = "player.editor_host";

impl EditorShellRuntime {
    pub(crate) fn publish_and_host_world_command(&mut self) -> Result<(), EngineError> {
        self.verify_created_world_command()?;
        let record = self
            .world_creation
            .active_record
            .as_ref()
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.world.publish.active_world".to_string(),
                reason: "world persistence verification produced no active record".to_string(),
            })?
            .clone();
        validate_document_playability(&record.document)?;
        let paths = WorldPublishPaths::from_env()?;
        fs::create_dir_all(&paths.root).map_err(|error| delivery_error("root", error))?;
        let project_id = record.project_id.clone();
        let title = record.spec.properties.display_name.clone();
        let tags = vec!["local_first".to_string(), "world_editor".to_string()];
        call_mcp_project_tool(
            NEW_OPEN_SAVE_TOOL,
            json!({
                "request_id": "editor-world-publish-project",
                "requested_by": "litd-editor-gui",
                "state_path": paths.state_path,
                "state_id": "editor-world-project-state",
                "ledger_path": paths.project_ledger,
                "ledger_id": "editor-world-project-ledger",
                "action": ProjectLifecycleAction::New,
                "project_id": project_id.clone(),
                "title": title,
                "version": "0.1.0",
                "tags": tags,
                "project_path": paths.project_path,
                "snapshot_label": "editor-world-publish",
                "document": record.document
            }),
        )?;
        let thumbnail_source = PathBuf::from(&record.spec.properties.preview_asset_ref);
        if !thumbnail_source.is_file() {
            return Err(delivery_error(
                "thumbnail.source",
                format!(
                    "preview asset is not a readable file: {}",
                    thumbnail_source.display()
                ),
            ));
        }
        fs::copy(&thumbnail_source, &paths.thumbnail_path)
            .map_err(|error| delivery_error("thumbnail.copy", error))?;
        let publish_id = publish_id_for_revision(&project_id, &record.document.revision_id);
        let package_path = paths.package_path(&publish_id);

        call_mcp_project_tool(
            PUBLISH_LITDGAME_TOOL,
            json!({
                "request_id": format!("publish-request.world.v1.{}", &publish_id["publish.world.v1.".len()..]),
                "publish_id": publish_id,
                "requested_by": "litd-editor-gui",
                "state_path": paths.state_path,
                "state_id": "editor-world-project-state",
                "ledger_path": paths.publish_ledger,
                "ledger_id": "editor-world-publish-ledger",
                "project_path": paths.project_path,
                "package_path": package_path,
                "catalog_path": paths.catalog_path,
                "share_id": format!(
                    "share.world.v1.{}",
                    sha256_hex(format!("{}:{}", project_id, record.document.revision_id).as_bytes())
                ),
                "created_by": "litd-editor-gui",
                "host_port": HOST_PORT,
                "max_package_bytes": MAX_PACKAGE_BYTES,
                "title": record.spec.properties.display_name,
                "version": "0.1.0",
                "summary": record.spec.properties.description,
                "tags": ["local_first", "world_editor"],
                "thumbnail_path": paths.thumbnail_path,
                "min_spec_tags": []
            }),
        )?;
        let catalog = read_publish_catalog(&paths.catalog_path)?;
        let published = catalog
            .catalog
            .entries
            .iter()
            .find(|entry| {
                entry.project_id == project_id
                    && entry.revision_id == record.document.revision_id
                    && entry.document_fingerprint == record.document_fingerprint
            })
            .ok_or_else(|| {
                delivery_error(
                    "publish.readback",
                    format!("publish catalog has no entry for project {project_id}"),
                )
            })?;
        let content_address = published.content_address.clone();

        call_mcp_project_tool(
            DELIVERY_LITDGAME_TOOL,
            json!({
                "request_id": "editor-world-deliver-package",
                "requested_by": "litd-editor-gui",
                "state_path": paths.state_path,
                "state_id": "editor-world-project-state",
                "ledger_path": paths.delivery_ledger,
                "ledger_id": "editor-world-delivery-ledger",
                "catalog_path": paths.catalog_path,
                "delivery_manifest_path": paths.delivery_manifest,
                "delivery_store_id": "editor-world-local-store",
                "blob_root_path": paths.blob_root,
                "install_manifest_path": paths.install_manifest,
                "install_id": "editor-world-install",
                "install_root_path": paths.install_root,
                "content_address": content_address,
                "delivered_by": "litd-editor-gui",
                "installed_by": "litd-editor-gui"
            }),
        )?;
        call_mcp_project_tool(
            HUB_LAUNCHER_TOOL,
            json!({
                "request_id": "editor-world-hub-readback",
                "requested_by": "litd-editor-gui",
                "state_path": paths.state_path,
                "state_id": "editor-world-project-state",
                "ledger_path": paths.hub_ledger,
                "ledger_id": "editor-world-hub-ledger",
                "catalog_path": paths.catalog_path,
                "install_manifest_path": paths.install_manifest,
                "hub_state_path": paths.hub_state,
                "hub_id": "editor-world-local-hub",
                "query": title_for_hub(&record.spec.properties.display_name),
                "required_tags": ["local_first"],
                "installed_only": true,
                "sort": "title_asc"
            }),
        )?;
        let lobby_id = format!(
            "lobby.world_{}",
            published
                .publish_id
                .strip_prefix("publish.world.v1.")
                .ok_or_else(|| delivery_error(
                    "share.publish_id",
                    "publish id has an invalid prefix"
                ))?
        );
        let host = configured_host()?;
        let transport = if is_loopback_host(&host) {
            MultiplayerTransport::Loopback
        } else {
            MultiplayerTransport::Lan
        };
        let endpoint = json!({
            "transport": transport,
            "host": host,
            "port": HOST_PORT,
            "path": format!("/lobby/{lobby_id}")
        });
        let common = json!({
            "requested_by": "litd-editor-gui",
            "state_path": paths.state_path,
            "state_id": "editor-world-project-state",
            "hub_state_path": paths.hub_state,
            "install_manifest_path": paths.install_manifest,
            "multiplayer_state_path": paths.multiplayer_state,
            "multiplayer_state_id": "editor-world-multiplayer-state",
            "lobby_id": lobby_id,
            "content_address": content_address,
            "host_player_id": "player.editor_host",
            "max_players": self.world_scenario.suggested_players_max,
            "endpoint": endpoint
        });
        let mut host_args = common.clone();
        host_args["request_id"] = json!("editor-world-host-lobby");
        host_args["ledger_path"] = json!(paths.multiplayer_ledger);
        host_args["ledger_id"] = json!("editor-world-multiplayer-ledger");
        host_args["action"] = json!("host_lobby");
        call_mcp_project_tool(MULTIPLAYER_SESSION_TOOL, host_args)?;
        let mut server_args = common;
        server_args["request_id"] = json!("editor-world-start-server");
        server_args["ledger_path"] = json!(paths.server_ledger);
        server_args["ledger_id"] = json!("editor-world-server-ledger");
        server_args["action"] = json!("start_authoritative_server");
        server_args["server_id"] = json!(format!(
            "server.world_{}",
            published
                .publish_id
                .strip_prefix("publish.world.v1.")
                .ok_or_else(|| delivery_error(
                    "server.publish_id",
                    "publish id has an invalid prefix"
                ))?
        ));
        server_args["deterministic_tick_rate_hz"] = json!(TICK_RATE_HZ);
        server_args["simulation_probe_ticks"] = json!(PROBE_TICKS);
        server_args["calyx_agent_count"] = json!(1);
        call_mcp_project_tool(MULTIPLAYER_SESSION_TOOL, server_args)?;
        let multiplayer = read_multiplayer_session_state(&paths.multiplayer_state)?;
        let server = multiplayer
            .state
            .servers
            .iter()
            .find(|server| server.lobby_id == lobby_id)
            .ok_or_else(|| delivery_error("server.readback", "started server is missing"))?;
        if !server.runtime_lock_verified
            || !server.playable_on_litd_runtime
            || server.content_address != published.content_address
        {
            return Err(delivery_error(
                "server.readback",
                "server readback failed runtime, playable, or content-address checks",
            ));
        }
        self.world_creation.status = format!(
            "hosted:{}:{}:{}:{}",
            published.content_address,
            server.server_id,
            server.endpoint.host,
            published.package_sha256
        );
        self.world_creation.last_error.clear();
        Ok(())
    }

    pub(crate) fn share_hosted_world_command(&mut self) -> Result<(), EngineError> {
        self.verify_created_world_command()?;
        let record = self
            .world_creation
            .active_record
            .as_ref()
            .ok_or_else(|| delivery_error("share.active_world", "no active world record"))?
            .clone();
        let paths = WorldPublishPaths::from_env()?;
        let project_id = record.project_id.clone();
        let catalog = read_publish_catalog(&paths.catalog_path)?;
        let published = catalog
            .catalog
            .entries
            .iter()
            .find(|entry| {
                entry.project_id == project_id
                    && entry.revision_id == record.document.revision_id
                    && entry.document_fingerprint == record.document_fingerprint
            })
            .ok_or_else(|| {
                delivery_error(
                    "share.publish",
                    "active world has no published catalog entry",
                )
            })?;
        let publish_suffix = published
            .publish_id
            .strip_prefix("publish.world.v1.")
            .ok_or_else(|| {
                delivery_error("share.publish_id", "publish id has an invalid prefix")
            })?;
        let lobby_id = format!("lobby.world_{publish_suffix}");
        let multiplayer = read_multiplayer_session_state(&paths.multiplayer_state)?;
        let lobby = multiplayer
            .state
            .lobbies
            .iter()
            .find(|lobby| lobby.lobby_id == lobby_id)
            .ok_or_else(|| delivery_error("share.lobby", "hosted lobby is missing"))?;
        if lobby.content_address != published.content_address
            || !lobby.runtime_lock_verified
            || !lobby.playable_on_litd_runtime
        {
            return Err(delivery_error(
                "share.lobby",
                "hosted lobby failed content-address or runtime readback",
            ));
        }
        let host_account_exists = if paths.social_state.is_file() {
            let social = read_social_graph_state(&paths.social_state)?;
            if let Some(account) = social
                .state
                .accounts
                .iter()
                .find(|account| account.account_id == HOST_ACCOUNT_ID)
                && account.player_id != HOST_PLAYER_ID
            {
                return Err(delivery_error(
                    "share.account",
                    "host account exists with a different player identity",
                ));
            }
            social
                .state
                .accounts
                .iter()
                .any(|account| account.account_id == HOST_ACCOUNT_ID)
        } else {
            false
        };
        if !host_account_exists {
            call_mcp_project_tool(
                SOCIAL_GRAPH_TOOL,
                json!({
                    "request_id": "editor-world-share-account",
                    "requested_by": "litd-editor-gui",
                    "state_path": paths.state_path,
                    "state_id": "editor-world-project-state",
                    "ledger_path": paths.social_ledger,
                    "ledger_id": "editor-world-social-ledger",
                    "social_state_path": paths.social_state,
                    "social_state_id": "editor-world-social-state",
                    "multiplayer_state_path": paths.multiplayer_state,
                    "action": SocialGraphAction::CreateAccountProfile,
                    "account_id": HOST_ACCOUNT_ID,
                    "player_id": HOST_PLAYER_ID,
                    "profile_id": "profile.editor_host",
                    "handle": "editor_host",
                    "display_name": "Editor Host",
                    "tags": ["world_editor", "local_first"]
                }),
            )?;
        }
        let social = read_social_graph_state(&paths.social_state)?;
        let connection_id = format!("connection.world_{publish_suffix}");
        if let Some(connection) = social
            .state
            .join_connections
            .iter()
            .find(|connection| connection.connection_id == connection_id)
        {
            if connection.lobby_id != lobby_id
                || connection.content_address != published.content_address
                || connection.host != lobby.endpoint.host
                || connection.port != lobby.endpoint.port
                || connection.path != lobby.endpoint.path
            {
                return Err(delivery_error(
                    "share.readback",
                    "existing join connection drifted from hosted lobby",
                ));
            }
            self.world_creation.status = format!("shared:{}", connection.connect_string);
            self.world_creation.last_share_link = connection.connect_string.clone();
            self.world_creation.last_error.clear();
            return Ok(());
        }
        let mode = if is_loopback_host(&lobby.endpoint.host) {
            JoinConnectionMode::Localhost
        } else {
            JoinConnectionMode::Lan
        };
        let readback = call_mcp_project_tool(
            SOCIAL_GRAPH_TOOL,
            json!({
                "request_id": "editor-world-share-join-link",
                "requested_by": "litd-editor-gui",
                "state_path": paths.state_path,
                "state_id": "editor-world-project-state",
                "ledger_path": paths.social_ledger,
                "ledger_id": "editor-world-social-ledger",
                "social_state_path": paths.social_state,
                "social_state_id": "editor-world-social-state",
                "multiplayer_state_path": paths.multiplayer_state,
                "action": SocialGraphAction::CreateJoinConnection,
                "account_id": HOST_ACCOUNT_ID,
                "connection_id": connection_id,
                "join_connection_mode": mode,
                "lobby_id": lobby_id,
                "connect_host": lobby.endpoint.host,
                "connect_port": lobby.endpoint.port,
                "connect_path": lobby.endpoint.path
            }),
        )?;
        let connection = readback
            .result
            .get("operation")
            .and_then(|operation| operation.get("join_connection"))
            .and_then(|connection| connection.get("connect_string"))
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                delivery_error("share.readback", "join connection readback is missing")
            })?;
        let persisted = read_social_graph_state(&paths.social_state)?
            .state
            .join_connections
            .into_iter()
            .find(|entry| entry.connection_id == format!("connection.world_{publish_suffix}"))
            .ok_or_else(|| delivery_error("share.readback", "join connection was not persisted"))?;
        if persisted.content_address != published.content_address || persisted.lobby_id != lobby_id
        {
            return Err(delivery_error(
                "share.readback",
                "persisted join link identity drifted",
            ));
        }
        self.world_creation.status = format!("shared:{connection}");
        self.world_creation.last_share_link = connection.to_string();
        self.world_creation.last_error.clear();
        Ok(())
    }
}

struct WorldPublishPaths {
    root: PathBuf,
    state_path: PathBuf,
    project_ledger: PathBuf,
    publish_ledger: PathBuf,
    delivery_ledger: PathBuf,
    hub_ledger: PathBuf,
    multiplayer_ledger: PathBuf,
    server_ledger: PathBuf,
    project_path: PathBuf,
    catalog_path: PathBuf,
    thumbnail_path: PathBuf,
    delivery_manifest: PathBuf,
    blob_root: PathBuf,
    install_manifest: PathBuf,
    install_root: PathBuf,
    hub_state: PathBuf,
    multiplayer_state: PathBuf,
    social_state: PathBuf,
    social_ledger: PathBuf,
}
impl WorldPublishPaths {
    fn from_env() -> Result<Self, EngineError> {
        let root = env::var_os("LITD_EDITOR_MAP_BUILD_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("tmp/editor-map-build"));
        Ok(Self {
            state_path: root.join("editor-world-project-state.json"),
            project_ledger: root.join("editor-world-project-ledger.json"),
            publish_ledger: root.join("editor-world-publish-ledger.json"),
            delivery_ledger: root.join("editor-world-delivery-ledger.json"),
            hub_ledger: root.join("editor-world-hub-ledger.json"),
            multiplayer_ledger: root.join("editor-world-multiplayer-ledger.json"),
            server_ledger: root.join("editor-world-server-ledger.json"),
            project_path: root.join("active_world.litdworld"),
            catalog_path: root.join("editor-world-publish-catalog.json"),
            thumbnail_path: root.join("editor-world-thumbnail.png"),
            delivery_manifest: root.join("editor-world-delivery.json"),
            blob_root: root.join("editor-world-content-store"),
            install_manifest: root.join("editor-world-install.json"),
            install_root: root.join("editor-world-installed"),
            hub_state: root.join("editor-world-hub.json"),
            multiplayer_state: root.join("editor-world-multiplayer.json"),
            social_state: root.join("editor-world-social.json"),
            social_ledger: root.join("editor-world-social-ledger.json"),
            root,
        })
    }
}

impl WorldPublishPaths {
    fn package_path(&self, publish_id: &str) -> PathBuf {
        self.root
            .join(format!("active_world.{publish_id}.published.litdgame.json"))
    }
}

fn publish_id_for_revision(project_id: &str, revision_id: &str) -> String {
    format!(
        "publish.world.v1.{}",
        sha256_hex(format!("{}:{}", project_id, revision_id).as_bytes())
    )
}

fn configured_host() -> Result<String, EngineError> {
    let host = env::var("LITD_EDITOR_MULTIPLAYER_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    if host.trim().is_empty()
        || host
            .chars()
            .any(|ch| ch.is_whitespace() || matches!(ch, '/' | '?' | '#' | '&' | '='))
    {
        return Err(delivery_error(
            "host",
            "LITD_EDITOR_MULTIPLAYER_HOST must be a concrete host without URL delimiters",
        ));
    }
    Ok(host)
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

fn title_for_hub(title: &str) -> String {
    if title.trim().is_empty() {
        "Untitled World".to_string()
    } else {
        title.to_string()
    }
}

fn delivery_error(field: &str, reason: impl std::fmt::Display) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.world.publish.{field}"),
        reason: reason.to_string(),
    }
}
