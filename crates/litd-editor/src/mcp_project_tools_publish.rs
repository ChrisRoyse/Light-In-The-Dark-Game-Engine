use std::{fs, path::Path};

use litd_engine::EngineError;
use litd_hash::sha256_hex;
use serde_json::{Value, json};

#[path = "mcp_project_publish_replay.rs"]
mod publish_replay;
use publish_replay::{journal_record, publish_readback, read_publish_journal, replay_publish};

use crate::{
    mcp_tools::McpDomainTool,
    quick_share::{
        LITD_LOCK_IN_POLICY, LITD_RUNTIME_ID, QuickShareBuildRequest, QuickShareEndpoint,
        build_quick_share_package, load_quick_share_package, write_quick_share_package,
    },
};

use super::{
    LitdGamePackageRecord, LitdWorldProject, McpProjectStateReadback, McpProjectToolCallReadback,
    PublishLitdGameArgs, PublishOperationParameters, PublishOperationRecord, PublishedGameRecord,
    READ_PROJECT_TOOL, invalid_mcp_project,
    mcp_project_tools_store::{
        append_publish_operation, load_or_create_publish_catalog, read_mcp_project_state,
        write_publish_catalog,
    },
    mcp_project_tools_validation::{
        reverify_confined_before_write, validate_package_record, validate_path,
        validate_publish_metadata, validate_published_record, validate_request_identity,
    },
    parse_args, upsert_by, validate_mutating_route,
};

const MAX_PUBLISH_THUMBNAIL_BYTES: usize = 8 * 1024 * 1024;

pub(super) fn publish_litdgame(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpProjectToolCallReadback, EngineError> {
    validate_mutating_route(&route, READ_PROJECT_TOOL)?;
    let args: PublishLitdGameArgs = parse_args(&route.tool_name, arguments)?;
    // #1518: confine every tool-supplied path to the project root before any fs effect.
    crate::mcp_project_tools::mcp_project_tools_validation::confine_tool_paths(&[
        ("state_path", std::path::Path::new(&args.state_path)),
        ("ledger_path", std::path::Path::new(&args.ledger_path)),
        ("project_path", std::path::Path::new(&args.project_path)),
        ("package_path", std::path::Path::new(&args.package_path)),
        ("catalog_path", std::path::Path::new(&args.catalog_path)),
        ("thumbnail_path", std::path::Path::new(&args.thumbnail_path)),
    ])?;
    validate_request_identity(&args.request_id, &args.requested_by)?;
    validate_publish_metadata(
        &args.title,
        &args.version,
        &args.summary,
        &args.tags,
        &args.min_spec_tags,
    )?;
    let project = super::read_litdworld_project(&args.project_path)?;
    let thumbnail = read_publish_thumbnail(&args.thumbnail_path)?;
    let state_readback = read_mcp_project_state(&args.state_path)?;
    require_durable_project(&state_readback, &args, &project)?;
    let parameters = publish_parameters(&args, &project, &thumbnail);
    let publish_id = publish_id_from_request_id(&args.request_id);
    let journal = read_publish_journal(&args.ledger_path, &args.ledger_id)?;
    if let Some(operation) = journal
        .iter()
        .rev()
        .find(|operation| operation.publish_id == publish_id)
    {
        if operation.parameters != parameters {
            return Err(invalid_mcp_project(
                "publish.retry",
                "publish operation parameters differ from the persisted journal",
            ));
        }
        return replay_publish(
            &route,
            &args,
            &project,
            thumbnail,
            state_readback,
            operation,
        );
    }
    if Path::new(&args.package_path).exists() {
        return Err(invalid_mcp_project(
            "publish.package_path",
            "immutable package path already exists without a matching publish journal",
        ));
    }
    let package_record = package_project(
        &project,
        &args.package_path,
        &args.share_id,
        &args.created_by,
        args.host_port,
        args.max_package_bytes,
    )?;
    let publish_record = publish_record(&args, &project, &thumbnail, &package_record, &publish_id)?;
    let mut state = state_readback.state;
    upsert_by(
        &mut state.packages,
        |existing| existing.package_id == package_record.package_id,
        package_record.clone(),
    );
    upsert_by(
        &mut state.published_games,
        |existing| existing.publish_id == publish_record.publish_id,
        publish_record.clone(),
    );
    state.update_count = state.update_count.saturating_add(1);
    let (state_readback, _) = super::write_state_and_ledger(
        &route,
        &args.state_path,
        &args.ledger_path,
        &args.ledger_id,
        &args.request_id,
        &args.requested_by,
        "packaged and published runtime-locked .litdgame to local ecosystem catalog",
        vec![
            publish_record.project_id.clone(),
            publish_record.package_id.clone(),
            publish_record.publish_id.clone(),
        ],
        state,
    )?;
    append_publish_operation(
        &args.ledger_path,
        &args.ledger_id,
        journal_record(
            &parameters,
            &publish_record,
            &state_readback,
            None,
            "state_committed",
            false,
        ),
    )?;
    let mut catalog = load_or_create_publish_catalog(&args.catalog_path, "local-litd-ecosystem")?;
    upsert_by(
        &mut catalog.entries,
        |existing| existing.publish_id == publish_record.publish_id,
        publish_record.clone(),
    );
    catalog.entry_count = catalog.entries.len();
    let catalog_readback = write_publish_catalog(&args.catalog_path, &catalog)?;
    let ledger_readback = append_publish_operation(
        &args.ledger_path,
        &args.ledger_id,
        journal_record(
            &parameters,
            &publish_record,
            &state_readback,
            Some(catalog_readback.sha256.clone()),
            "completed",
            false,
        ),
    )?;
    Ok(publish_readback(
        &route,
        package_record,
        publish_record,
        false,
        catalog_readback,
        state_readback,
        ledger_readback,
    ))
}

fn require_durable_project(
    state: &McpProjectStateReadback,
    args: &PublishLitdGameArgs,
    project: &LitdWorldProject,
) -> Result<(), EngineError> {
    let record = state
        .state
        .projects
        .iter()
        .find(|record| record.project_id == project.project_id)
        .ok_or_else(|| {
            invalid_mcp_project(
                "publish.project",
                "project archive exists but its durable Aster project row is missing",
            )
        })?;
    if record.project_path != args.project_path
        || record.revision_id != project.document.revision_id
        || record.document_fingerprint != project.document_fingerprint
    {
        return Err(invalid_mcp_project(
            "publish.project",
            "project archive and durable project row disagree",
        ));
    }
    Ok(())
}

fn publish_parameters(
    args: &PublishLitdGameArgs,
    project: &LitdWorldProject,
    thumbnail: &PublishThumbnailReadback,
) -> PublishOperationParameters {
    PublishOperationParameters {
        project_id: project.project_id.clone(),
        revision_id: project.document.revision_id.clone(),
        document_fingerprint: project.document_fingerprint.clone(),
        request_id: args.request_id.clone(),
        requested_by: args.requested_by.clone(),
        state_path: args.state_path.clone(),
        state_id: args.state_id.clone(),
        ledger_path: args.ledger_path.clone(),
        ledger_id: args.ledger_id.clone(),
        project_path: args.project_path.clone(),
        package_path: args.package_path.clone(),
        catalog_path: args.catalog_path.clone(),
        share_id: args.share_id.clone(),
        created_by: args.created_by.clone(),
        host_port: args.host_port,
        max_package_bytes: args.max_package_bytes,
        title: args.title.clone(),
        version: args.version.clone(),
        summary: args.summary.clone(),
        tags: args.tags.clone(),
        thumbnail_path: thumbnail.path.clone(),
        thumbnail_sha256: thumbnail.sha256.clone(),
        min_spec_tags: args.min_spec_tags.clone(),
    }
}

fn publish_record(
    args: &PublishLitdGameArgs,
    project: &LitdWorldProject,
    thumbnail: &PublishThumbnailReadback,
    package: &LitdGamePackageRecord,
    publish_id: &str,
) -> Result<PublishedGameRecord, EngineError> {
    let record = PublishedGameRecord {
        project_id: project.project_id.clone(),
        package_id: package.package_id.clone(),
        publish_id: publish_id.to_string(),
        revision_id: package.revision_id.clone(),
        document_fingerprint: package.document_fingerprint.clone(),
        content_address: content_address_for_package(&package.package_sha256),
        title: args.title.clone(),
        version: args.version.clone(),
        summary: args.summary.clone(),
        tags: args.tags.clone(),
        min_spec_tags: args.min_spec_tags.clone(),
        package_path: package.package_path.clone(),
        package_sha256: package.package_sha256.clone(),
        package_bytes: package.package_bytes,
        thumbnail_path: thumbnail.path.clone(),
        thumbnail_sha256: thumbnail.sha256.clone(),
        thumbnail_bytes: thumbnail.bytes,
        thumbnail_media_type: thumbnail.media_type.clone(),
        runtime_id: LITD_RUNTIME_ID.to_string(),
        lock_in_policy: LITD_LOCK_IN_POLICY.to_string(),
        asset_count: package.asset_count,
        published_by: args.created_by.clone(),
    };
    validate_published_record(&record)?;
    Ok(record)
}

fn verify_published_artifact(package: &LitdGamePackageRecord) -> Result<(), EngineError> {
    let path = Path::new(&package.package_path);
    let bytes = fs::read(path).map_err(|error| {
        invalid_mcp_project(
            "publish.replay.package",
            format!("read {}: {error}", path.display()),
        )
    })?;
    if sha256_hex(&bytes) != package.package_sha256 || bytes.len() != package.package_bytes {
        return Err(invalid_mcp_project(
            "publish.replay.package",
            "package bytes or SHA-256 differ from the durable artifact record",
        ));
    }
    load_quick_share_package(path, LITD_RUNTIME_ID, "mcp.project.publish.replay")?;
    Ok(())
}

pub(super) fn package_project(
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
    // #1518: last confinement check before the quick-share package write closes the
    // symlink/junction TOCTOU window between the handler's confine_tool_paths and here.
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

struct PublishThumbnailReadback {
    path: String,
    sha256: String,
    bytes: usize,
    media_type: String,
}

fn read_publish_thumbnail(path: &str) -> Result<PublishThumbnailReadback, EngineError> {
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

fn publish_id_from_request_id(request_id: &str) -> String {
    format!("litd.publish.{request_id}")
}

fn content_address_for_package(package_sha256: &str) -> String {
    format!("litdgame.sha256.{package_sha256}")
}
