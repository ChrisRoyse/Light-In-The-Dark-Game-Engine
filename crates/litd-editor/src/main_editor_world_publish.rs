use std::{env, fs, path::PathBuf};

use litd_editor::mcp_project_tools::MultiplayerTransport;
use litd_editor::mcp_project_tools::{
    DELIVERY_LITDGAME_TOOL, HUB_LAUNCHER_TOOL, MULTIPLAYER_SESSION_TOOL, NEW_OPEN_SAVE_TOOL,
    PUBLISH_LITDGAME_TOOL, ProjectLifecycleAction, call_mcp_project_tool,
    read_multiplayer_session_state, read_publish_catalog,
};
use litd_engine::EngineError;
use serde_json::json;

use super::*;

const HOST_PORT: u16 = 37_891;
const MAX_PACKAGE_BYTES: usize = 64 * 1024 * 1024;
const TICK_RATE_HZ: u16 = 30;
const PROBE_TICKS: u64 = 3;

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
        let paths = WorldPublishPaths::from_env()?;
        fs::create_dir_all(&paths.root).map_err(|error| delivery_error("root", error))?;
        let project_id = format!(
            "project.world_{}",
            record
                .document_fingerprint
                .chars()
                .take(16)
                .collect::<String>()
        );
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

        call_mcp_project_tool(
            PUBLISH_LITDGAME_TOOL,
            json!({
                "request_id": "editor-world-publish-package",
                "requested_by": "litd-editor-gui",
                "state_path": paths.state_path,
                "state_id": "editor-world-project-state",
                "ledger_path": paths.publish_ledger,
                "ledger_id": "editor-world-publish-ledger",
                "project_path": paths.project_path,
                "package_path": paths.package_path,
                "catalog_path": paths.catalog_path,
                "share_id": format!("world-{}", record.document_fingerprint.chars().take(16).collect::<String>()),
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
            .filter(|entry| entry.project_id == project_id)
            .max_by_key(|entry| entry.publish_id.as_str())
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
            &published.publish_id["litd.publish.".len()..]
        );
        let endpoint = json!({
            "transport": MultiplayerTransport::Loopback,
            "host": "127.0.0.1",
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
            &published.publish_id["litd.publish.".len()..]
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
    package_path: PathBuf,
    catalog_path: PathBuf,
    thumbnail_path: PathBuf,
    delivery_manifest: PathBuf,
    blob_root: PathBuf,
    install_manifest: PathBuf,
    install_root: PathBuf,
    hub_state: PathBuf,
    multiplayer_state: PathBuf,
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
            package_path: root.join("active_world.published.litdgame.json"),
            catalog_path: root.join("editor-world-publish-catalog.json"),
            thumbnail_path: root.join("editor-world-thumbnail.png"),
            delivery_manifest: root.join("editor-world-delivery.json"),
            blob_root: root.join("editor-world-content-store"),
            install_manifest: root.join("editor-world-install.json"),
            install_root: root.join("editor-world-installed"),
            hub_state: root.join("editor-world-hub.json"),
            multiplayer_state: root.join("editor-world-multiplayer.json"),
            root,
        })
    }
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
