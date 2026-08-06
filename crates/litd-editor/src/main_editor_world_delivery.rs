use std::{env, path::PathBuf};

use litd_editor::play::validate_document_playability;
use litd_editor::quick_share::{
    LITD_RUNTIME_ID, QuickShareBuildRequest, QuickShareEndpoint, build_quick_share_package,
    load_quick_share_package, write_quick_share_package,
};
use litd_engine::EngineError;

use super::*;

const DEFAULT_SHARE_PORT: u16 = 37_891;
const MAX_SHARE_PACKAGE_BYTES: usize = 64 * 1024 * 1024;

impl EditorShellRuntime {
    pub(crate) fn package_active_world_command(&mut self) -> Result<(), EngineError> {
        self.verify_created_world_command()?;
        let record = self
            .world_creation
            .active_record
            .as_ref()
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.world_delivery.package.active_world".to_string(),
                reason: "world persistence verification produced no active record".to_string(),
            })?
            .clone();
        validate_document_playability(&record.document)?;

        let share_id = format!(
            "world-{}",
            record
                .document_fingerprint
                .chars()
                .take(16)
                .collect::<String>()
        );
        let request = QuickShareBuildRequest::new(
            share_id.clone(),
            "litd-editor-world-panel",
            QuickShareEndpoint::loopback(&share_id, DEFAULT_SHARE_PORT),
            MAX_SHARE_PACKAGE_BYTES,
        );
        let package = build_quick_share_package(&record.document, &request)?;
        let package_path = share_package_path();
        let writeback =
            write_quick_share_package(&package_path, &package, MAX_SHARE_PACKAGE_BYTES)?;
        let client = load_quick_share_package(
            &package_path,
            LITD_RUNTIME_ID,
            "litd-editor-world-panel.package-readback",
        )?;
        if client.document_fingerprint != record.document_fingerprint
            || !client.world_hash_matches
            || !client.runtime_lock_verified
        {
            return Err(EngineError::UiRenderInvalidConfig {
                field: "editor.world_delivery.package.readback".to_string(),
                reason: format!(
                    "package readback drifted: source={} client={} world_hash_matches={} runtime_lock_verified={}",
                    record.document_fingerprint,
                    client.document_fingerprint,
                    client.world_hash_matches,
                    client.runtime_lock_verified,
                ),
            });
        }

        self.world_creation.status = format!(
            "packaged:{}:{}:{}",
            writeback.package_path, writeback.sha256, client.host_resolution.host_uri,
        );
        self.world_creation.last_error.clear();
        Ok(())
    }
}

fn share_package_path() -> PathBuf {
    env::var_os("LITD_EDITOR_MAP_BUILD_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("tmp/editor-map-build"))
        .join("active_world.litdgame.json")
}
