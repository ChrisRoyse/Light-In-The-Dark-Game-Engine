use litd_hash::sha256_hex;
use std::{collections::BTreeSet, fs, path::Path};

use litd_engine::{EngineError, game_package::compute_runtime_manifest_fingerprint};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    asset_products::AssetProduct,
    asset_vault::AssetVaultCatalog,
    history::{EditorDocument, stable_fingerprint},
    play::PlaySession,
};

pub use litd_engine::game_package::{
    LITD_LOCK_IN_POLICY, LITD_LOWERED_DOCUMENT_SCHEMA,
    LITD_QUICK_SHARE_SCHEMA as QUICK_SHARE_SCHEMA, LITD_RUNTIME_ID,
};

#[path = "quick_share_store.rs"]
mod quick_share_store;

pub use quick_share_store::{
    QuickShareAsterReadback, parse_quick_share_ledger, read_quick_share_ledger,
    write_quick_share_ledger,
};

pub const QUICK_SHARE_LEDGER_SCHEMA: &str = "litd.quick_share.ledger.v1";
pub const QUICK_SHARE_GUI_ROUTE: &str = "egui://editor.project/quick_share";
pub const QUICK_SHARE_TOOL_NAME: &str = "litd.editor.project.quick_share_playtest";
pub const QUICK_SHARE_READBACK_TOOL: &str = "litd.editor.project.read_quick_share";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickShareHostMode {
    Loopback,
    Lan,
    Host,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickShareEndpoint {
    pub mode: QuickShareHostMode,
    pub host: String,
    pub port: u16,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickShareBuildRequest {
    pub share_id: String,
    pub created_by: String,
    pub endpoint: QuickShareEndpoint,
    pub runtime_id: String,
    pub max_package_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickShareAssetRef {
    pub product_id: String,
    pub source_relative_path: String,
    pub source_sha256: String,
    pub source_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickShareSourceProvenance {
    pub calyx_document_id: String,
    pub revision_id: String,
    pub source_document_fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuickSharePackage {
    pub schema: String,
    pub share_id: String,
    pub package_id: String,
    pub created_by: String,
    pub runtime_id: String,
    pub lock_in_policy: String,
    pub gui_route: String,
    pub tool_name: String,
    pub readback_tool_name: String,
    pub endpoint: QuickShareEndpoint,
    pub host_uri: String,
    pub document: Value,
    pub source_provenance: QuickShareSourceProvenance,
    pub document_fingerprint: String,
    pub play_build_fingerprint: String,
    pub asset_count: usize,
    pub assets: Vec<QuickShareAssetRef>,
    pub manifest_fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickSharePackageWriteback {
    pub package_path: String,
    pub bytes: usize,
    pub sha256: String,
    pub host_uri: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickShareHostResolution {
    pub host_uri: String,
    pub mode: QuickShareHostMode,
    pub resolved_host: String,
    pub port: u16,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickShareClientReadback {
    pub package_id: String,
    pub loaded_by: String,
    pub runtime_id: String,
    pub package_sha256: String,
    pub document_fingerprint: String,
    pub play_build_fingerprint: String,
    pub world_hash_matches: bool,
    pub runtime_lock_verified: bool,
    pub host_resolution: QuickShareHostResolution,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickShareLedger {
    pub schema: String,
    pub ledger_id: String,
    pub share_id: String,
    pub package_id: String,
    pub package_path: String,
    pub package_sha256: String,
    pub package_bytes: usize,
    pub host_uri: String,
    pub resolved_host: String,
    pub document_fingerprint: String,
    pub client_document_fingerprint: String,
    pub play_build_fingerprint: String,
    pub client_play_build_fingerprint: String,
    pub world_hash_matches: bool,
    pub runtime_lock_verified: bool,
    pub asset_count: usize,
}

impl QuickShareEndpoint {
    pub fn loopback(share_id: &str, port: u16) -> Self {
        Self {
            mode: QuickShareHostMode::Loopback,
            host: "127.0.0.1".to_string(),
            port,
            path: format!("/share/{share_id}"),
        }
    }

    pub fn uri(&self) -> String {
        format!("litd-share://{}:{}{}", self.host, self.port, self.path)
    }
}

impl QuickShareBuildRequest {
    pub fn new(
        share_id: impl Into<String>,
        created_by: impl Into<String>,
        endpoint: QuickShareEndpoint,
        max_package_bytes: usize,
    ) -> Self {
        Self {
            share_id: share_id.into(),
            created_by: created_by.into(),
            endpoint,
            runtime_id: LITD_RUNTIME_ID.to_string(),
            max_package_bytes,
        }
    }
}

pub fn build_quick_share_package(
    document: &EditorDocument,
    request: &QuickShareBuildRequest,
) -> Result<QuickSharePackage, EngineError> {
    validate_request(request)?;
    document.validate()?;
    let assets = collect_verified_assets(document)?;
    let session = PlaySession::start_from_document(document)?;
    let play_build_fingerprint = stable_fingerprint(&session.build)?;
    let source_provenance =
        build_source_provenance(document, session.build.source_fingerprint.clone())?;
    let lowered_document =
        lower_document_for_runtime(document, &session, &assets, &play_build_fingerprint)?;
    let document_fingerprint = stable_fingerprint(&lowered_document)?;
    let package_id = format!("litd.quick_share.{}", clean_segment(&request.share_id));
    let manifest_fingerprint = compute_manifest_fingerprint(
        &request.share_id,
        &request.created_by,
        &request.runtime_id,
        &request.endpoint,
        &document_fingerprint,
        &play_build_fingerprint,
        &assets,
    )?;
    let package = QuickSharePackage {
        schema: QUICK_SHARE_SCHEMA.to_string(),
        share_id: request.share_id.clone(),
        package_id,
        created_by: request.created_by.clone(),
        runtime_id: request.runtime_id.clone(),
        lock_in_policy: LITD_LOCK_IN_POLICY.to_string(),
        gui_route: QUICK_SHARE_GUI_ROUTE.to_string(),
        tool_name: QUICK_SHARE_TOOL_NAME.to_string(),
        readback_tool_name: QUICK_SHARE_READBACK_TOOL.to_string(),
        endpoint: request.endpoint.clone(),
        host_uri: request.endpoint.uri(),
        document: lowered_document,
        source_provenance,
        document_fingerprint,
        play_build_fingerprint,
        asset_count: assets.len(),
        assets,
        manifest_fingerprint,
    };
    validate_package(&package)?;
    let bytes = package_bytes(&package)?;
    if bytes.len() > request.max_package_bytes {
        tracing::error!(
            share_id = %request.share_id,
            bytes = bytes.len(),
            max_package_bytes = request.max_package_bytes,
            code = "LITD-QUICK-SHARE-PACKAGE-LIMIT",
            "quick-share package rejected by size limit"
        );
        return invalid_quick_share(
            "package.size",
            format!(
                "package bytes {} exceed limit {}",
                bytes.len(),
                request.max_package_bytes
            ),
        );
    }
    Ok(package)
}

fn build_source_provenance(
    document: &EditorDocument,
    source_document_fingerprint: String,
) -> Result<QuickShareSourceProvenance, EngineError> {
    let provenance = QuickShareSourceProvenance {
        calyx_document_id: document.calyx_document_id.clone(),
        revision_id: document.revision_id.clone(),
        source_document_fingerprint,
    };
    validate_source_provenance(&provenance)?;
    Ok(provenance)
}

fn lower_document_for_runtime(
    document: &EditorDocument,
    session: &PlaySession,
    assets: &[QuickShareAssetRef],
    play_build_fingerprint: &str,
) -> Result<Value, EngineError> {
    let mut objects = serde_json::Map::new();
    for binding in &session.build.spawned_bodies {
        let Some(source_object) = document.objects.get(&binding.object_id) else {
            return invalid_quick_share(
                "lowered_document.objects",
                format!("play build references missing object {}", binding.object_id),
            );
        };
        objects.insert(
            source_object.id.clone(),
            json!({
                "id": source_object.id,
                "kind": source_object.kind,
                "body_id": binding.body_id,
                "transform": source_object.transform,
                "properties": source_object.properties,
            }),
        );
    }
    let source_provenance =
        build_source_provenance(document, session.build.source_fingerprint.clone())?;
    let lowered_assets = lowered_asset_products(assets)?;
    let lowered = json!({
        "schema": LITD_LOWERED_DOCUMENT_SCHEMA,
        "calyx_document_id": document.calyx_document_id,
        "revision_id": document.revision_id,
        "source_provenance": source_provenance,
        "play_build_fingerprint": play_build_fingerprint,
        "lowered_artifacts": {
            "camera_rig": session.build.camera_rig,
            "camera_config": session.build.camera_config,
            "camera_pose": session.build.camera_pose,
            "sim_seed": session.build.sim_seed,
            "spawned_bodies": session.build.spawned_bodies,
            "snapshot": session.build.snapshot,
            "presentation": session.build.presentation,
            "visible_instance_ids": session.build.visible_instance_ids,
            "draw_batches": session.build.draw_batches,
        },
        "objects": objects,
        "regions": document.regions,
        "terrain_cells": document.terrain_cells,
        "asset_products": lowered_assets,
    });
    validate_lowered_runtime_document(&lowered, play_build_fingerprint, assets)?;
    Ok(lowered)
}

pub fn write_quick_share_package(
    path: &Path,
    package: &QuickSharePackage,
    max_package_bytes: usize,
) -> Result<QuickSharePackageWriteback, EngineError> {
    validate_package(package)?;
    let bytes = package_bytes(package)?;
    if bytes.len() > max_package_bytes {
        return invalid_quick_share(
            "package.write.size",
            format!(
                "package bytes {} exceed limit {max_package_bytes}",
                bytes.len()
            ),
        );
    }
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| {
            quick_share_error(
                "package.mkdir",
                format!("create {}: {error}", parent.display()),
            )
        })?;
    }
    let tmp_path = path.with_extension("litdgame.json.tmp");
    fs::write(&tmp_path, &bytes).map_err(|error| {
        quick_share_error(
            "package.write_tmp",
            format!("write {}: {error}", tmp_path.display()),
        )
    })?;
    if path.exists() {
        fs::remove_file(path).map_err(|error| {
            quick_share_error(
                "package.replace",
                format!("remove {}: {error}", path.display()),
            )
        })?;
    }
    fs::rename(&tmp_path, path).map_err(|error| {
        quick_share_error(
            "package.rename",
            format!(
                "rename {} -> {}: {error}",
                tmp_path.display(),
                path.display()
            ),
        )
    })?;
    let readback = fs::read(path).map_err(|error| {
        quick_share_error(
            "package.readback",
            format!("read {}: {error}", path.display()),
        )
    })?;
    if readback != bytes {
        return invalid_quick_share("package.readback", "package bytes changed after write");
    }
    Ok(QuickSharePackageWriteback {
        package_path: path.display().to_string(),
        bytes: readback.len(),
        sha256: sha256_hex(&readback),
        host_uri: package.host_uri.clone(),
    })
}

pub fn load_quick_share_package(
    path: &Path,
    expected_runtime_id: &str,
    loaded_by: impl Into<String>,
) -> Result<QuickShareClientReadback, EngineError> {
    validate_token("client.expected_runtime_id", expected_runtime_id)?;
    let loaded_by = loaded_by.into();
    validate_token("client.loaded_by", &loaded_by)?;
    let bytes = fs::read(path).map_err(|error| {
        quick_share_error("package.load", format!("read {}: {error}", path.display()))
    })?;
    let package = parse_quick_share_package(&bytes)?;
    if package.runtime_id != expected_runtime_id {
        tracing::error!(
            package_id = %package.package_id,
            package_runtime = %package.runtime_id,
            expected_runtime_id,
            code = "LITD-QUICK-SHARE-RUNTIME-LOCK",
            "quick-share package rejected by runtime lock"
        );
        return invalid_quick_share(
            "runtime_lock",
            format!(
                "package runtime {} cannot run on {expected_runtime_id}",
                package.runtime_id
            ),
        );
    }
    let document_fingerprint = stable_fingerprint(&package.document)?;
    let play_build_fingerprint = lowered_play_build_fingerprint(&package.document)?;
    let resolution = resolve_quick_share_endpoint(&package.endpoint)?;
    let world_hash_matches = document_fingerprint == package.document_fingerprint
        && play_build_fingerprint == package.play_build_fingerprint;
    if !world_hash_matches {
        return invalid_quick_share(
            "client.world_hash",
            "loaded client world hash differs from package manifest",
        );
    }
    Ok(QuickShareClientReadback {
        package_id: package.package_id,
        loaded_by,
        runtime_id: expected_runtime_id.to_string(),
        package_sha256: sha256_hex(&bytes),
        document_fingerprint,
        play_build_fingerprint,
        world_hash_matches,
        runtime_lock_verified: true,
        host_resolution: resolution,
    })
}

pub fn parse_quick_share_package(bytes: &[u8]) -> Result<QuickSharePackage, EngineError> {
    let package = serde_json::from_slice::<QuickSharePackage>(bytes).map_err(|error| {
        EngineError::SerializationFailed {
            format: "json",
            reason: format!("parse quick-share package: {error}"),
        }
    })?;
    validate_package(&package)?;
    Ok(package)
}

pub fn build_quick_share_ledger(
    ledger_id: impl Into<String>,
    package: &QuickSharePackage,
    writeback: &QuickSharePackageWriteback,
    client: &QuickShareClientReadback,
) -> Result<QuickShareLedger, EngineError> {
    validate_package(package)?;
    validate_writeback(writeback, package)?;
    validate_client_readback(client, package)?;
    let ledger = QuickShareLedger {
        schema: QUICK_SHARE_LEDGER_SCHEMA.to_string(),
        ledger_id: ledger_id.into(),
        share_id: package.share_id.clone(),
        package_id: package.package_id.clone(),
        package_path: writeback.package_path.clone(),
        package_sha256: writeback.sha256.clone(),
        package_bytes: writeback.bytes,
        host_uri: package.host_uri.clone(),
        resolved_host: client.host_resolution.resolved_host.clone(),
        document_fingerprint: package.document_fingerprint.clone(),
        client_document_fingerprint: client.document_fingerprint.clone(),
        play_build_fingerprint: package.play_build_fingerprint.clone(),
        client_play_build_fingerprint: client.play_build_fingerprint.clone(),
        world_hash_matches: client.world_hash_matches,
        runtime_lock_verified: client.runtime_lock_verified,
        asset_count: package.asset_count,
    };
    validate_quick_share_ledger(&ledger)?;
    Ok(ledger)
}

pub fn validate_quick_share_ledger(ledger: &QuickShareLedger) -> Result<(), EngineError> {
    if ledger.schema != QUICK_SHARE_LEDGER_SCHEMA
        || !crate::row_safe_ledger_id::is_row_safe_ledger_id(&ledger.ledger_id)
        || ledger.share_id.trim().is_empty()
        || ledger.package_id.trim().is_empty()
        || ledger.package_path.trim().is_empty()
        || ledger.package_sha256.trim().is_empty()
        || ledger.host_uri.trim().is_empty()
        || ledger.resolved_host.trim().is_empty()
        || ledger.asset_count == 0
        || ledger.package_bytes == 0
    {
        return invalid_quick_share("ledger", "required ledger fields are missing");
    }
    validate_sha256_hex("ledger.package_sha256", &ledger.package_sha256)?;
    if ledger.document_fingerprint != ledger.client_document_fingerprint
        || ledger.play_build_fingerprint != ledger.client_play_build_fingerprint
        || !ledger.world_hash_matches
        || !ledger.runtime_lock_verified
    {
        return invalid_quick_share(
            "ledger.readback",
            "client readback must match package world hashes and runtime lock",
        );
    }
    Ok(())
}

pub fn resolve_quick_share_endpoint(
    endpoint: &QuickShareEndpoint,
) -> Result<QuickShareHostResolution, EngineError> {
    validate_endpoint(endpoint)?;
    Ok(QuickShareHostResolution {
        host_uri: endpoint.uri(),
        mode: endpoint.mode,
        resolved_host: match endpoint.mode {
            QuickShareHostMode::Loopback => "127.0.0.1".to_string(),
            QuickShareHostMode::Lan | QuickShareHostMode::Host => endpoint.host.clone(),
        },
        port: endpoint.port,
        path: endpoint.path.clone(),
    })
}

fn validate_request(request: &QuickShareBuildRequest) -> Result<(), EngineError> {
    validate_token("request.share_id", &request.share_id)?;
    validate_token("request.created_by", &request.created_by)?;
    validate_token("request.runtime_id", &request.runtime_id)?;
    validate_endpoint(&request.endpoint)?;
    if request.runtime_id != LITD_RUNTIME_ID {
        return invalid_quick_share(
            "request.runtime_id",
            "quick-share builds must target LitD runtime",
        );
    }
    if request.max_package_bytes == 0 {
        return invalid_quick_share(
            "request.max_package_bytes",
            "max package bytes must be non-zero",
        );
    }
    Ok(())
}

fn validate_endpoint(endpoint: &QuickShareEndpoint) -> Result<(), EngineError> {
    validate_token("endpoint.host", &endpoint.host)?;
    validate_token("endpoint.path", &endpoint.path)?;
    if endpoint.port == 0 {
        return invalid_quick_share("endpoint.port", "port must be non-zero");
    }
    if !endpoint.path.starts_with("/share/") {
        return invalid_quick_share("endpoint.path", "quick-share path must start with /share/");
    }
    match endpoint.mode {
        QuickShareHostMode::Loopback => {
            if !matches!(endpoint.host.as_str(), "127.0.0.1" | "localhost" | "::1") {
                return invalid_quick_share(
                    "endpoint.loopback",
                    "loopback quick-share host must stay on loopback",
                );
            }
        }
        QuickShareHostMode::Lan | QuickShareHostMode::Host => {
            if endpoint.host == "0.0.0.0" || endpoint.host == "::" {
                return invalid_quick_share(
                    "endpoint.host",
                    "wildcard share hosts are not accepted as resolvable client endpoints",
                );
            }
        }
    }
    Ok(())
}

fn validate_package(package: &QuickSharePackage) -> Result<(), EngineError> {
    if package.schema != QUICK_SHARE_SCHEMA
        || package.share_id.trim().is_empty()
        || package.package_id.trim().is_empty()
        || package.created_by.trim().is_empty()
        || package.runtime_id != LITD_RUNTIME_ID
        || package.lock_in_policy != LITD_LOCK_IN_POLICY
        || package.gui_route != QUICK_SHARE_GUI_ROUTE
        || package.tool_name != QUICK_SHARE_TOOL_NAME
        || package.readback_tool_name != QUICK_SHARE_READBACK_TOOL
        || package.host_uri != package.endpoint.uri()
        || package.asset_count != package.assets.len()
        || package.asset_count == 0
        || package.manifest_fingerprint.trim().is_empty()
    {
        return invalid_quick_share("package", "required package fields are invalid");
    }
    let expected_package_id = format!("litd.quick_share.{}", clean_segment(&package.share_id));
    if package.package_id != expected_package_id {
        return invalid_quick_share("package.package_id", "package id does not match share id");
    }
    validate_endpoint(&package.endpoint)?;
    validate_source_provenance(&package.source_provenance)?;
    validate_lowered_runtime_document(
        &package.document,
        &package.play_build_fingerprint,
        &package.assets,
    )?;
    if lowered_source_provenance(&package.document)? != package.source_provenance {
        return invalid_quick_share(
            "package.source_provenance",
            "package source provenance does not match lowered document",
        );
    }
    validate_stable_fingerprint(
        "package.document_fingerprint",
        &package.document_fingerprint,
    )?;
    validate_stable_fingerprint(
        "package.play_build_fingerprint",
        &package.play_build_fingerprint,
    )?;
    validate_stable_fingerprint(
        "package.manifest_fingerprint",
        &package.manifest_fingerprint,
    )?;
    if stable_fingerprint(&package.document)? != package.document_fingerprint {
        return invalid_quick_share(
            "package.document_fingerprint",
            "document fingerprint drifted",
        );
    }
    if lowered_play_build_fingerprint(&package.document)? != package.play_build_fingerprint {
        return invalid_quick_share(
            "package.play_build_fingerprint",
            "play build fingerprint drifted",
        );
    }
    let expected_manifest = compute_manifest_fingerprint(
        &package.share_id,
        &package.created_by,
        &package.runtime_id,
        &package.endpoint,
        &package.document_fingerprint,
        &package.play_build_fingerprint,
        &package.assets,
    )?;
    if package.manifest_fingerprint != expected_manifest {
        return invalid_quick_share(
            "package.manifest_fingerprint",
            "manifest fingerprint does not match package content",
        );
    }
    validate_asset_refs(&package.assets)
}

fn validate_source_provenance(provenance: &QuickShareSourceProvenance) -> Result<(), EngineError> {
    validate_token(
        "source_provenance.calyx_document_id",
        &provenance.calyx_document_id,
    )?;
    validate_token("source_provenance.revision_id", &provenance.revision_id)?;
    validate_stable_fingerprint(
        "source_provenance.source_document_fingerprint",
        &provenance.source_document_fingerprint,
    )
}

fn validate_lowered_runtime_document(
    document: &Value,
    expected_play_build_fingerprint: &str,
    assets: &[QuickShareAssetRef],
) -> Result<(), EngineError> {
    let Some(document_object) = document.as_object() else {
        return invalid_quick_share(
            "document",
            "quick-share package document must be a lowered runtime object",
        );
    };
    if document_object.get("schema").and_then(Value::as_str) != Some(LITD_LOWERED_DOCUMENT_SCHEMA) {
        return invalid_quick_share(
            "document.schema",
            format!("quick-share package document must use {LITD_LOWERED_DOCUMENT_SCHEMA}"),
        );
    }
    if lowered_play_build_fingerprint(document)? != expected_play_build_fingerprint {
        return invalid_quick_share(
            "document.play_build_fingerprint",
            "lowered document play build fingerprint does not match package",
        );
    }
    let Some(provenance) = document_object
        .get("source_provenance")
        .and_then(Value::as_object)
    else {
        return invalid_quick_share(
            "document.source_provenance",
            "lowered document must preserve source provenance",
        );
    };
    validate_token(
        "document.source_provenance.calyx_document_id",
        provenance
            .get("calyx_document_id")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    )?;
    validate_token(
        "document.source_provenance.revision_id",
        provenance
            .get("revision_id")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    )?;
    validate_stable_fingerprint(
        "document.source_provenance.source_document_fingerprint",
        provenance
            .get("source_document_fingerprint")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    )?;
    if document_object
        .get("lowered_artifacts")
        .and_then(Value::as_object)
        .is_none_or(serde_json::Map::is_empty)
    {
        return invalid_quick_share(
            "document.lowered_artifacts",
            "lowered document must carry runtime artifacts",
        );
    }
    if document_object
        .get("objects")
        .and_then(Value::as_object)
        .is_none_or(serde_json::Map::is_empty)
    {
        return invalid_quick_share(
            "document.objects",
            "lowered document must carry runtime objects",
        );
    }
    let expected_assets = lowered_asset_products(assets)?;
    if document_object.get("asset_products") != Some(&expected_assets) {
        return invalid_quick_share(
            "document.asset_products",
            "lowered document asset refs do not match package asset manifest",
        );
    }
    Ok(())
}

fn lowered_asset_products(assets: &[QuickShareAssetRef]) -> Result<Value, EngineError> {
    let mut map = serde_json::Map::new();
    for asset in assets {
        if map.contains_key(&asset.product_id) {
            return invalid_quick_share("document.asset_products", "duplicate asset product id");
        }
        map.insert(
            asset.product_id.clone(),
            serde_json::to_value(asset).map_err(|error| {
                quick_share_error(
                    "document.asset_products",
                    format!("serialize asset ref: {error}"),
                )
            })?,
        );
    }
    Ok(Value::Object(map))
}

fn lowered_play_build_fingerprint(document: &Value) -> Result<String, EngineError> {
    let Some(value) = document
        .get("play_build_fingerprint")
        .and_then(Value::as_str)
    else {
        return invalid_quick_share(
            "document.play_build_fingerprint",
            "lowered document is missing play build fingerprint",
        );
    };
    validate_stable_fingerprint("document.play_build_fingerprint", value)?;
    Ok(value.to_string())
}

fn lowered_source_provenance(document: &Value) -> Result<QuickShareSourceProvenance, EngineError> {
    let value = document.get("source_provenance").cloned().ok_or_else(|| {
        quick_share_error(
            "document.source_provenance",
            "lowered document is missing source provenance",
        )
    })?;
    let provenance: QuickShareSourceProvenance =
        serde_json::from_value(value).map_err(|error| {
            quick_share_error(
                "document.source_provenance",
                format!("parse source provenance: {error}"),
            )
        })?;
    validate_source_provenance(&provenance)?;
    Ok(provenance)
}

fn validate_writeback(
    writeback: &QuickSharePackageWriteback,
    package: &QuickSharePackage,
) -> Result<(), EngineError> {
    validate_token("writeback.package_path", &writeback.package_path)?;
    validate_sha256_hex("writeback.sha256", &writeback.sha256)?;
    if writeback.bytes == 0 || writeback.host_uri != package.host_uri {
        return invalid_quick_share("writeback", "writeback bytes and host uri must be valid");
    }
    Ok(())
}

fn validate_client_readback(
    client: &QuickShareClientReadback,
    package: &QuickSharePackage,
) -> Result<(), EngineError> {
    validate_token("client.loaded_by", &client.loaded_by)?;
    validate_sha256_hex("client.package_sha256", &client.package_sha256)?;
    if client.package_id != package.package_id
        || client.runtime_id != LITD_RUNTIME_ID
        || client.document_fingerprint != package.document_fingerprint
        || client.play_build_fingerprint != package.play_build_fingerprint
        || !client.world_hash_matches
        || !client.runtime_lock_verified
    {
        return invalid_quick_share("client", "client readback does not match package");
    }
    Ok(())
}

fn collect_verified_assets(
    document: &EditorDocument,
) -> Result<Vec<QuickShareAssetRef>, EngineError> {
    if document.asset_products.is_empty() {
        return invalid_quick_share(
            "assets",
            "quick-share package requires at least one asset product",
        );
    }
    let catalog = AssetVaultCatalog::load_default_cached()?;
    let mut refs = Vec::new();
    for product in document.asset_products.values() {
        product.validate()?;
        validate_product_against_vault(product, &catalog)?;
        refs.push(QuickShareAssetRef {
            product_id: product.product_id.clone(),
            source_relative_path: product.source_relative_path.clone(),
            source_sha256: product.source_sha256.clone(),
            source_bytes: product.source_bytes,
        });
    }
    refs.sort_by(|left, right| left.product_id.cmp(&right.product_id));
    validate_asset_refs(&refs)?;
    Ok(refs)
}

fn validate_product_against_vault(
    product: &AssetProduct,
    catalog: &AssetVaultCatalog,
) -> Result<(), EngineError> {
    let Some(record) = catalog
        .records()
        .iter()
        .find(|record| record.relative_path == product.source_relative_path)
    else {
        tracing::error!(
            product_id = %product.product_id,
            source_relative_path = %product.source_relative_path,
            code = "LITD-QUICK-SHARE-STALE-ASSET",
            "quick-share product rejected because asset vault record is missing"
        );
        return invalid_quick_share(
            "assets.vault",
            format!(
                "missing asset vault record {}",
                product.source_relative_path
            ),
        );
    };
    if record.sha256 != product.source_sha256 || record.bytes_on_disk != product.source_bytes {
        tracing::error!(
            product_id = %product.product_id,
            source_relative_path = %product.source_relative_path,
            expected_sha256 = %record.sha256,
            product_sha256 = %product.source_sha256,
            code = "LITD-QUICK-SHARE-STALE-ASSET",
            "quick-share product rejected because asset provenance is stale"
        );
        return invalid_quick_share(
            "assets.stale",
            format!(
                "asset product {} does not match vault manifest",
                product.product_id
            ),
        );
    }
    Ok(())
}

fn validate_asset_refs(assets: &[QuickShareAssetRef]) -> Result<(), EngineError> {
    if assets.is_empty() {
        return invalid_quick_share("assets", "asset manifest must not be empty");
    }
    let mut seen = BTreeSet::new();
    for asset in assets {
        validate_token("asset.product_id", &asset.product_id)?;
        validate_token("asset.source_relative_path", &asset.source_relative_path)?;
        validate_token("asset.source_sha256", &asset.source_sha256)?;
        if asset.source_bytes == 0 {
            return invalid_quick_share("asset.source_bytes", "asset bytes must be non-zero");
        }
        validate_sha256_hex("asset.source_sha256", &asset.source_sha256)?;
        if !seen.insert(asset.product_id.clone()) {
            return invalid_quick_share("assets.duplicate", "duplicate asset product id");
        }
    }
    Ok(())
}

fn compute_manifest_fingerprint(
    share_id: &str,
    created_by: &str,
    runtime_id: &str,
    endpoint: &QuickShareEndpoint,
    document_fingerprint: &str,
    play_build_fingerprint: &str,
    assets: &[QuickShareAssetRef],
) -> Result<String, EngineError> {
    compute_runtime_manifest_fingerprint(
        share_id,
        created_by,
        runtime_id,
        endpoint,
        document_fingerprint,
        play_build_fingerprint,
        assets,
    )
}

fn package_bytes(package: &QuickSharePackage) -> Result<Vec<u8>, EngineError> {
    serde_json::to_vec_pretty(package).map_err(|error| EngineError::SerializationFailed {
        format: "json",
        reason: format!("serialize quick-share package: {error}"),
    })
}

fn validate_token(field: &str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty() || value.contains(['\n', '\r', '\t']) {
        return invalid_quick_share(field, "value must be non-empty and single-line");
    }
    Ok(())
}

fn validate_sha256_hex(field: &str, value: &str) -> Result<(), EngineError> {
    validate_token(field, value)?;
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return invalid_quick_share(field, "value must be 64 lowercase hex chars");
    }
    Ok(())
}

fn validate_stable_fingerprint(field: &str, value: &str) -> Result<(), EngineError> {
    validate_token(field, value)?;
    if value.len() != 16 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return invalid_quick_share(field, "value must be a 16-char stable fingerprint");
    }
    Ok(())
}

fn clean_segment(value: &str) -> String {
    value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

fn invalid_quick_share<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(quick_share_error(field, reason))
}

fn quick_share_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    let field = format!("editor.quick_share.{}", field.into());
    let reason = reason.into();
    tracing::error!(
        field = %field,
        reason = %reason,
        code = "LITD-QUICK-SHARE-VALIDATION",
        "quick-share operation rejected"
    );
    EngineError::UiRenderInvalidConfig { field, reason }
}

#[cfg(test)]
#[path = "quick_share_tests.rs"]
mod tests;
