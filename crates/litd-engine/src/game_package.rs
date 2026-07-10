//! Runtime package validation for ecosystem-locked `.litdgame` artifacts.
//!
//! The editor can author packages, but the game runner must independently
//! reject anything that is not bound to the LitD runtime and manifest.

use litd_hash::sha256_hex;
use std::{fs, path::Path};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::EngineError;

pub const LITD_RUNTIME_ID: &str = "litd.engine.runtime.v1";
pub const LITD_LOCK_IN_POLICY: &str = "litd-runtime-only";
pub const LITD_QUICK_SHARE_SCHEMA: &str = "litd.quick_share.playtest_package.v1";
pub const LITD_GAME_READBACK_SCHEMA: &str = "litd.game.runtime_package.readback.v1";
pub const LITD_LOWERED_DOCUMENT_SCHEMA: &str = "litd.lowered_document.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimePackageHostMode {
    Loopback,
    Lan,
    Host,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimePackageEndpoint {
    pub mode: RuntimePackageHostMode,
    pub host: String,
    pub port: u16,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimePackageAssetRef {
    pub product_id: String,
    pub source_relative_path: String,
    pub source_sha256: String,
    pub source_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimePackageDocumentSummary {
    pub top_level_key_count: usize,
    pub document_schema: Option<String>,
    pub document_id: Option<String>,
    pub revision_id: Option<String>,
    pub lowered_artifact_count: usize,
    pub object_count: usize,
    pub unit_count: usize,
    pub region_count: usize,
    pub terrain_cell_count: usize,
    pub asset_product_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimePackageReadback {
    pub schema: String,
    pub package_path: String,
    pub package_id: String,
    pub share_id: String,
    pub loaded_by: String,
    pub runtime_id: String,
    pub lock_in_policy: String,
    pub package_sha256: String,
    pub package_bytes: usize,
    pub host_uri: String,
    pub resolved_host: String,
    pub document_fingerprint: String,
    pub play_build_fingerprint: String,
    pub manifest_fingerprint: String,
    pub document: Value,
    pub document_summary: RuntimePackageDocumentSummary,
    pub asset_count: usize,
    pub assets: Vec<RuntimePackageAssetRef>,
    /// Manifest STRUCTURE + envelope fingerprint verified. This does NOT imply
    /// asset-byte integrity — see `asset_bytes_verified` (#1464).
    pub manifest_integrity_verified: bool,
    pub runtime_lock_verified: bool,
    pub playable_on_litd_runtime: bool,
    /// True only when every declared asset was present next to the package and
    /// its bytes hashed to the declared `source_sha256` (#1464). False when the
    /// asset bytes are not co-located with the package (e.g. a manifest-only
    /// bytes inspection, or an installed package that ships no asset bytes — see
    /// the follow-up architecture issue for bundling). A present-but-mismatched
    /// asset fails the load loudly rather than setting this false.
    pub asset_bytes_verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeGameRunReport {
    pub schema: String,
    pub runtime_id: String,
    pub package_path: String,
    pub package_sha256: String,
    pub package_bytes: usize,
    pub package_id: String,
    pub share_id: String,
    pub document_fingerprint: String,
    pub play_build_fingerprint: String,
    pub document_summary: RuntimePackageDocumentSummary,
    pub manifest_integrity_verified: bool,
    pub runtime_lock_verified: bool,
    pub playable_on_litd_runtime: bool,
    pub asset_bytes_verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RuntimePackageEnvelope {
    schema: String,
    share_id: String,
    package_id: String,
    created_by: String,
    runtime_id: String,
    lock_in_policy: String,
    endpoint: RuntimePackageEndpoint,
    host_uri: String,
    document: Value,
    document_fingerprint: String,
    play_build_fingerprint: String,
    asset_count: usize,
    assets: Vec<RuntimePackageAssetRef>,
    manifest_fingerprint: String,
}

impl RuntimePackageEndpoint {
    pub fn uri(&self) -> String {
        format!("litd-share://{}:{}{}", self.host, self.port, self.path)
    }

    pub fn resolved_host(&self) -> String {
        match self.mode {
            RuntimePackageHostMode::Loopback => "127.0.0.1".to_string(),
            RuntimePackageHostMode::Lan | RuntimePackageHostMode::Host => self.host.clone(),
        }
    }
}

pub fn load_runtime_locked_package(
    path: &Path,
    loaded_by: impl Into<String>,
) -> Result<RuntimePackageReadback, EngineError> {
    validate_package_path(path)?;
    let loaded_by = loaded_by.into();
    validate_token("loaded_by", &loaded_by)?;
    let bytes = fs::read(path).map_err(|error| {
        game_package_error("package.read", format!("read {}: {error}", path.display()))
    })?;
    let mut readback =
        inspect_runtime_locked_package_bytes(path, &bytes, LITD_RUNTIME_ID, loaded_by)?;
    // #1464: verify asset bytes against their declared source_sha256 when they
    // are co-located with the package. A present-but-mismatched asset (corrupted
    // or substituted) fails the load loudly; an asset that ships no bytes here
    // leaves asset_bytes_verified false rather than silently claiming integrity.
    let package_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let verified = verify_package_assets(package_dir, &readback.assets)?;
    readback.asset_bytes_verified =
        !readback.assets.is_empty() && verified == readback.assets.len();
    Ok(readback)
}

/// Hash each co-located asset file against its declared `source_sha256` and byte
/// count. Returns how many declared assets were present AND verified. A missing
/// asset file is skipped (its bytes are not co-located with the package — the
/// current install ships a manifest only); a present asset whose bytes do not
/// match is a corrupted/substituted asset and fails loud (#1464).
fn verify_package_assets(
    package_dir: &Path,
    assets: &[RuntimePackageAssetRef],
) -> Result<usize, EngineError> {
    let mut verified = 0_usize;
    for asset in assets {
        let asset_path = package_dir.join(&asset.source_relative_path);
        let bytes = match fs::read(&asset_path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(game_package_error(
                    "asset.read",
                    format!("read {}: {error}", asset_path.display()),
                ));
            }
        };
        if bytes.len() as u64 != asset.source_bytes {
            return Err(game_package_error(
                "asset.source_bytes",
                format!(
                    "{} byte length {} does not match declared {}",
                    asset.product_id,
                    bytes.len(),
                    asset.source_bytes
                ),
            ));
        }
        let actual = sha256_hex(&bytes);
        if actual != asset.source_sha256 {
            return Err(game_package_error(
                "asset.source_sha256",
                format!(
                    "{} content hash {} does not match declared {} (corrupted or substituted asset)",
                    asset.product_id, actual, asset.source_sha256
                ),
            ));
        }
        verified += 1;
    }
    Ok(verified)
}

pub fn inspect_runtime_locked_package_bytes(
    path: &Path,
    bytes: &[u8],
    expected_runtime_id: &str,
    loaded_by: impl Into<String>,
) -> Result<RuntimePackageReadback, EngineError> {
    validate_package_path(path)?;
    validate_token("expected_runtime_id", expected_runtime_id)?;
    let loaded_by = loaded_by.into();
    validate_token("loaded_by", &loaded_by)?;
    if bytes.is_empty() {
        return invalid_game_package("package.bytes", "package file is empty");
    }
    let value = serde_json::from_slice::<Value>(bytes).map_err(|error| {
        EngineError::SerializationFailed {
            format: "json",
            reason: format!("parse runtime package: {error}"),
        }
    })?;
    let document_summary = summarize_runtime_document(&value)?;
    let package = serde_json::from_value::<RuntimePackageEnvelope>(value).map_err(|error| {
        EngineError::SerializationFailed {
            format: "json",
            reason: format!("parse runtime package envelope: {error}"),
        }
    })?;
    validate_runtime_package_envelope(&package, expected_runtime_id)?;
    Ok(RuntimePackageReadback {
        schema: LITD_GAME_READBACK_SCHEMA.to_string(),
        package_path: path.display().to_string(),
        package_id: package.package_id,
        share_id: package.share_id,
        loaded_by,
        runtime_id: expected_runtime_id.to_string(),
        lock_in_policy: LITD_LOCK_IN_POLICY.to_string(),
        package_sha256: sha256_hex(bytes),
        package_bytes: bytes.len(),
        host_uri: package.endpoint.uri(),
        resolved_host: package.endpoint.resolved_host(),
        document_fingerprint: package.document_fingerprint,
        play_build_fingerprint: package.play_build_fingerprint,
        manifest_fingerprint: package.manifest_fingerprint,
        document: package.document,
        document_summary,
        asset_count: package.asset_count,
        assets: package.assets,
        manifest_integrity_verified: true,
        runtime_lock_verified: true,
        playable_on_litd_runtime: true,
        // Byte-only inspection has no filesystem access to the asset files, so it
        // cannot verify asset bytes. `load_runtime_locked_package` upgrades this
        // when the assets are co-located with the package (#1464).
        asset_bytes_verified: false,
    })
}

pub fn build_runtime_game_run_report(readback: &RuntimePackageReadback) -> RuntimeGameRunReport {
    RuntimeGameRunReport {
        schema: "litd.game.runner.readback.v1".to_string(),
        runtime_id: readback.runtime_id.clone(),
        package_path: readback.package_path.clone(),
        package_sha256: readback.package_sha256.clone(),
        package_bytes: readback.package_bytes,
        package_id: readback.package_id.clone(),
        share_id: readback.share_id.clone(),
        document_fingerprint: readback.document_fingerprint.clone(),
        play_build_fingerprint: readback.play_build_fingerprint.clone(),
        document_summary: readback.document_summary.clone(),
        manifest_integrity_verified: readback.manifest_integrity_verified,
        runtime_lock_verified: readback.runtime_lock_verified,
        playable_on_litd_runtime: readback.playable_on_litd_runtime,
        asset_bytes_verified: readback.asset_bytes_verified,
    }
}

pub fn compute_runtime_manifest_fingerprint<E, A>(
    share_id: &str,
    created_by: &str,
    runtime_id: &str,
    endpoint: &E,
    document_fingerprint: &str,
    play_build_fingerprint: &str,
    assets: &[A],
) -> Result<String, EngineError>
where
    E: Serialize,
    A: Serialize,
{
    stable_package_fingerprint(&(
        share_id,
        created_by,
        runtime_id,
        endpoint,
        document_fingerprint,
        play_build_fingerprint,
        assets,
    ))
}

pub fn stable_package_fingerprint<T: Serialize>(value: &T) -> Result<String, EngineError> {
    litd_hash::stable_fingerprint(value).map_err(|error| EngineError::SerializationFailed {
        format: "ron",
        reason: error.to_string(),
    })
}

fn validate_runtime_package_envelope(
    package: &RuntimePackageEnvelope,
    expected_runtime_id: &str,
) -> Result<(), EngineError> {
    if package.runtime_id != expected_runtime_id || package.runtime_id != LITD_RUNTIME_ID {
        tracing::error!(
            package_id = %package.package_id,
            package_runtime = %package.runtime_id,
            expected_runtime_id,
            code = "LITD-GAME-PACKAGE-RUNTIME-LOCK",
            "game package rejected by runtime lock"
        );
        return invalid_game_package(
            "runtime_lock",
            format!(
                "package runtime {} cannot run on {expected_runtime_id}",
                package.runtime_id
            ),
        );
    }
    if package.schema != LITD_QUICK_SHARE_SCHEMA
        || package.lock_in_policy != LITD_LOCK_IN_POLICY
        || package.host_uri != package.endpoint.uri()
        || package.asset_count == 0
        || package.asset_count != package.assets.len()
    {
        return invalid_game_package("envelope", "required runtime package fields are invalid");
    }
    validate_token("share_id", &package.share_id)?;
    validate_token("package_id", &package.package_id)?;
    validate_token("created_by", &package.created_by)?;
    validate_token("document_fingerprint", &package.document_fingerprint)?;
    validate_token("play_build_fingerprint", &package.play_build_fingerprint)?;
    validate_fingerprint("manifest_fingerprint", &package.manifest_fingerprint)?;
    let expected_package_id = format!("litd.quick_share.{}", clean_segment(&package.share_id));
    if package.package_id != expected_package_id {
        return invalid_game_package("package_id", "package id does not match share id");
    }
    validate_endpoint(&package.endpoint)?;
    validate_asset_refs(&package.assets)?;
    let expected_manifest = compute_runtime_manifest_fingerprint(
        &package.share_id,
        &package.created_by,
        &package.runtime_id,
        &package.endpoint,
        &package.document_fingerprint,
        &package.play_build_fingerprint,
        &package.assets,
    )?;
    if package.manifest_fingerprint != expected_manifest {
        return invalid_game_package(
            "manifest_fingerprint",
            "manifest fingerprint does not match runtime package envelope",
        );
    }
    Ok(())
}

fn validate_endpoint(endpoint: &RuntimePackageEndpoint) -> Result<(), EngineError> {
    validate_token("endpoint.host", &endpoint.host)?;
    validate_token("endpoint.path", &endpoint.path)?;
    if endpoint.port == 0 {
        return invalid_game_package("endpoint.port", "port must be non-zero");
    }
    if !endpoint.path.starts_with("/share/") {
        return invalid_game_package(
            "endpoint.path",
            "runtime package path must start with /share/",
        );
    }
    if matches!(endpoint.mode, RuntimePackageHostMode::Loopback)
        && !matches!(endpoint.host.as_str(), "127.0.0.1" | "localhost" | "::1")
    {
        return invalid_game_package("endpoint.loopback", "loopback host must stay on loopback");
    }
    if matches!(
        endpoint.mode,
        RuntimePackageHostMode::Lan | RuntimePackageHostMode::Host
    ) && matches!(endpoint.host.as_str(), "0.0.0.0" | "::")
    {
        return invalid_game_package("endpoint.host", "wildcard hosts are not playable endpoints");
    }
    Ok(())
}

fn validate_asset_refs(assets: &[RuntimePackageAssetRef]) -> Result<(), EngineError> {
    for asset in assets {
        validate_token("asset.product_id", &asset.product_id)?;
        validate_token("asset.source_relative_path", &asset.source_relative_path)?;
        validate_sha256_hex("asset.source_sha256", &asset.source_sha256)?;
        if asset.source_bytes == 0 {
            return invalid_game_package("asset.source_bytes", "asset bytes must be non-zero");
        }
    }
    Ok(())
}

fn validate_runtime_document_payload(value: &Value) -> Result<(), EngineError> {
    let Some(document) = value.get("document").and_then(Value::as_object) else {
        return invalid_game_package(
            "document",
            "runtime package must carry lowered document data",
        );
    };
    if document.get("schema").and_then(Value::as_str) != Some(LITD_LOWERED_DOCUMENT_SCHEMA) {
        return invalid_game_package(
            "document.schema",
            format!("runtime package document schema must be {LITD_LOWERED_DOCUMENT_SCHEMA}"),
        );
    }
    Ok(())
}

fn summarize_runtime_document(value: &Value) -> Result<RuntimePackageDocumentSummary, EngineError> {
    validate_runtime_document_payload(value)?;
    let document = value
        .get("document")
        .and_then(Value::as_object)
        .expect("validate_runtime_document_payload accepted only object documents");
    Ok(RuntimePackageDocumentSummary {
        top_level_key_count: document.len(),
        document_schema: string_field(document, "schema"),
        document_id: string_field(document, "calyx_document_id")
            .or_else(|| string_field(document, "document_id")),
        revision_id: string_field(document, "revision_id"),
        lowered_artifact_count: object_field_len(document, "lowered_artifacts"),
        object_count: object_field_len(document, "objects"),
        unit_count: unit_object_count(document),
        region_count: object_field_len(document, "regions"),
        terrain_cell_count: object_field_len(document, "terrain_cells"),
        asset_product_count: object_field_len(document, "asset_products"),
    })
}

fn string_field(document: &serde_json::Map<String, Value>, field: &str) -> Option<String> {
    document
        .get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(ToOwned::to_owned)
}

fn object_field_len(document: &serde_json::Map<String, Value>, field: &str) -> usize {
    document
        .get(field)
        .and_then(Value::as_object)
        .map_or(0, serde_json::Map::len)
}

fn unit_object_count(document: &serde_json::Map<String, Value>) -> usize {
    document
        .get("objects")
        .and_then(Value::as_object)
        .map(|objects| {
            objects
                .values()
                .filter(|object| object.get("kind").and_then(Value::as_str) == Some("Unit"))
                .count()
        })
        .unwrap_or(0)
}

fn validate_package_path(path: &Path) -> Result<(), EngineError> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| game_package_error("package_path", "path must include a UTF-8 file name"))?;
    if !(file_name.ends_with(".litdgame") || file_name.ends_with(".litdgame.json")) {
        return invalid_game_package(
            "package_path.extension",
            "package path must end in .litdgame or .litdgame.json",
        );
    }
    Ok(())
}

fn validate_token(field: &str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty() || value.contains(['\n', '\r', '\t']) {
        return invalid_game_package(field, "value must be non-empty and single-line");
    }
    Ok(())
}

fn validate_fingerprint(field: &str, value: &str) -> Result<(), EngineError> {
    validate_token(field, value)?;
    if value.len() != 16 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return invalid_game_package(field, "value must be a 16-char stable fingerprint");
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
        return invalid_game_package(field, "value must be 64 lowercase hex chars");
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

fn invalid_game_package<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(game_package_error(field, reason))
}

fn game_package_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    let field = format!("litd_game.package.{}", field.into());
    let reason = reason.into();
    tracing::error!(
        field = %field,
        reason = %reason,
        code = "LITD-GAME-PACKAGE-VALIDATION",
        "game package operation rejected"
    );
    EngineError::GamePackageInvalidConfig { field, reason }
}
