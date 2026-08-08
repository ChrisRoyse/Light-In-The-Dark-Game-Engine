use std::{fs, path::Path};

use litd_engine::EngineError;
use litd_hash::sha256_hex;

use crate::quick_share::{
    LITD_LOCK_IN_POLICY, LITD_RUNTIME_ID, QuickShareBuildRequest, QuickShareEndpoint,
    build_quick_share_package, load_quick_share_package, parse_quick_share_package,
    write_quick_share_package,
};

use super::{
    super::mcp_project_tools_validation::{
        reverify_confined_before_write, validate_package_record, validate_path,
    },
    LitdGamePackageRecord, LitdWorldProject, invalid_mcp_project,
};

const MAX_PUBLISH_THUMBNAIL_BYTES: usize = 8 * 1024 * 1024;

pub(crate) struct PublishThumbnailReadback {
    pub(crate) path: String,
    pub(crate) sha256: String,
    pub(crate) bytes: usize,
    pub(crate) media_type: String,
}

pub(crate) fn package_project(
    project: &LitdWorldProject,
    package_path: &str,
    share_id: &str,
    created_by: &str,
    host_port: u16,
    max_package_bytes: usize,
) -> Result<LitdGamePackageRecord, EngineError> {
    let request = QuickShareBuildRequest::new(
        share_id.to_string(),
        created_by.to_string(),
        QuickShareEndpoint::loopback(share_id, host_port),
        max_package_bytes,
    );
    let package = build_quick_share_package(&project.document, &request)?;
    reverify_confined_before_write("package_path", Path::new(package_path))?;
    let writeback =
        write_quick_share_package(Path::new(package_path), &package, max_package_bytes)?;
    let client = load_quick_share_package(
        Path::new(package_path),
        LITD_RUNTIME_ID,
        "mcp.project.package.readback",
    )?;
    let record = LitdGamePackageRecord {
        project_id: project.project_id.clone(),
        package_id: package.package_id.clone(),
        revision_id: project.document.revision_id.clone(),
        package_path: writeback.package_path.clone(),
        package_sha256: writeback.sha256.clone(),
        package_bytes: writeback.bytes,
        runtime_id: LITD_RUNTIME_ID.to_string(),
        lock_in_policy: LITD_LOCK_IN_POLICY.to_string(),
        host_uri: writeback.host_uri.clone(),
        document_fingerprint: package.document_fingerprint.clone(),
        play_build_fingerprint: package.play_build_fingerprint.clone(),
        world_hash_matches: client.world_hash_matches,
        runtime_lock_verified: client.runtime_lock_verified,
        asset_count: package.asset_count,
    };
    validate_package_record(&record)?;
    Ok(record)
}

pub(super) fn read_existing_package(
    project: &LitdWorldProject,
    package_path: &str,
    share_id: &str,
    max_package_bytes: usize,
) -> Result<LitdGamePackageRecord, EngineError> {
    let path = Path::new(package_path);
    validate_path("package_path", path)?;
    let metadata = fs::metadata(path).map_err(|error| {
        invalid_mcp_project(
            "publish.package.readback",
            format!("read metadata for {}: {error}", path.display()),
        )
    })?;
    if metadata.len() == 0 || metadata.len() as usize > max_package_bytes {
        return Err(invalid_mcp_project(
            "publish.package.readback",
            format!(
                "existing package bytes must be in 1..={max_package_bytes}, got {}",
                metadata.len()
            ),
        ));
    }
    let bytes = fs::read(path).map_err(|error| {
        invalid_mcp_project(
            "publish.package.readback",
            format!("read {}: {error}", path.display()),
        )
    })?;
    let package = parse_quick_share_package(&bytes)?;
    if package.share_id != share_id
        || package.source_provenance.calyx_document_id != project.document.calyx_document_id
        || package.source_provenance.revision_id != project.document.revision_id
    {
        return Err(invalid_mcp_project(
            "publish.package.readback",
            "existing immutable package provenance differs from the requested project revision",
        ));
    }
    let client = load_quick_share_package(path, LITD_RUNTIME_ID, "mcp.project.package.resume")?;
    let record = LitdGamePackageRecord {
        project_id: project.project_id.clone(),
        package_id: package.package_id.clone(),
        revision_id: project.document.revision_id.clone(),
        package_path: path.display().to_string(),
        package_sha256: sha256_hex(&bytes),
        package_bytes: bytes.len(),
        runtime_id: LITD_RUNTIME_ID.to_string(),
        lock_in_policy: LITD_LOCK_IN_POLICY.to_string(),
        host_uri: package.host_uri.clone(),
        document_fingerprint: package.document_fingerprint.clone(),
        play_build_fingerprint: package.play_build_fingerprint.clone(),
        world_hash_matches: client.world_hash_matches,
        runtime_lock_verified: client.runtime_lock_verified,
        asset_count: package.asset_count,
    };
    validate_package_record(&record)?;
    Ok(record)
}

pub(super) fn read_publish_thumbnail(path: &str) -> Result<PublishThumbnailReadback, EngineError> {
    let path_ref = Path::new(path);
    validate_path("publish.thumbnail_path", path_ref)?;
    let bytes = fs::read(path_ref).map_err(|error| {
        invalid_mcp_project(
            "publish.thumbnail.read",
            format!("read {}: {error}", path_ref.display()),
        )
    })?;
    if bytes.is_empty() || bytes.len() > MAX_PUBLISH_THUMBNAIL_BYTES {
        return Err(invalid_mcp_project(
            "publish.thumbnail.size",
            format!(
                "thumbnail bytes must be in 1..={MAX_PUBLISH_THUMBNAIL_BYTES}, got {}",
                bytes.len()
            ),
        ));
    }
    let media_type = detect_thumbnail_media_type(path_ref, &bytes)?;
    Ok(PublishThumbnailReadback {
        path: path_ref.display().to_string(),
        sha256: sha256_hex(&bytes),
        bytes: bytes.len(),
        media_type,
    })
}

fn detect_thumbnail_media_type(path: &Path, bytes: &[u8]) -> Result<String, EngineError> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let media_type = match extension.as_str() {
        "png" if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => "image/png",
        "jpg" | "jpeg" if bytes.starts_with(&[0xff, 0xd8, 0xff]) => "image/jpeg",
        "webp" if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" => {
            "image/webp"
        }
        _ => {
            return Err(invalid_mcp_project(
                "publish.thumbnail.format",
                "thumbnail must be png, jpg/jpeg, or webp with matching magic bytes",
            ));
        }
    };
    Ok(media_type.to_string())
}
