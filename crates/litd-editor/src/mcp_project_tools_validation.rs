use std::path::Path;

use litd_engine::EngineError;

use super::{
    LitdGamePackageRecord, LitdWorldProject, ProjectLifecycleRecord, invalid_mcp_project,
    mcp_project_tools_store::McpProjectState,
};

pub fn validate_request_identity(request_id: &str, requested_by: &str) -> Result<(), EngineError> {
    validate_id("request_id", request_id)?;
    validate_id("requested_by", requested_by)
}

pub fn validate_project_file(project: &LitdWorldProject) -> Result<(), EngineError> {
    if project.schema != super::MCP_LITDWORLD_SCHEMA
        || project.issue != 926
        || project.source_of_truth != "LitD project .litdworld JSON"
        || project.document_fingerprint.trim().is_empty()
    {
        return Err(invalid_mcp_project(
            "project",
            "schema, issue, source, and fingerprint are required",
        ));
    }
    validate_project_metadata(
        &project.project_id,
        &project.title,
        &project.version,
        &project.tags,
        &project.snapshot_label,
    )?;
    project.document.validate()?;
    Ok(())
}

pub fn validate_project_metadata(
    project_id: &str,
    title: &str,
    version: &str,
    tags: &[String],
    snapshot_label: &str,
) -> Result<(), EngineError> {
    validate_id("project_id", project_id)?;
    validate_single_line("title", title)?;
    validate_single_line("version", version)?;
    validate_single_line("snapshot_label", snapshot_label)?;
    validate_id_list("tags", tags)?;
    Ok(())
}

pub fn validate_project_record(record: &ProjectLifecycleRecord) -> Result<(), EngineError> {
    validate_project_metadata(
        &record.project_id,
        &record.title,
        &record.version,
        &record.tags,
        &record.snapshot_label,
    )?;
    validate_single_line("project_path", &record.project_path)?;
    validate_single_line("document_fingerprint", &record.document_fingerprint)?;
    validate_single_line("revision_id", &record.revision_id)?;
    if record.object_count == 0 || record.unit_count == 0 {
        return Err(invalid_mcp_project(
            "project.record",
            "project must contain at least one object and one Unit for playtest",
        ));
    }
    Ok(())
}

pub fn validate_playtest_ticks(ticks: u64) -> Result<(), EngineError> {
    if !(1..=36_000).contains(&ticks) {
        return Err(invalid_mcp_project(
            "playtest.ticks",
            "ticks must be in 1..=36000",
        ));
    }
    Ok(())
}

pub fn validate_package_record(record: &LitdGamePackageRecord) -> Result<(), EngineError> {
    validate_id("package.project_id", &record.project_id)?;
    validate_id("package.package_id", &record.package_id)?;
    validate_single_line("package.path", &record.package_path)?;
    validate_sha256("package.sha256", &record.package_sha256)?;
    validate_single_line("package.runtime_id", &record.runtime_id)?;
    validate_single_line("package.lock_in_policy", &record.lock_in_policy)?;
    validate_single_line("package.host_uri", &record.host_uri)?;
    validate_single_line("package.document_fingerprint", &record.document_fingerprint)?;
    validate_single_line(
        "package.play_build_fingerprint",
        &record.play_build_fingerprint,
    )?;
    if record.package_bytes == 0 || record.asset_count == 0 {
        return Err(invalid_mcp_project(
            "package",
            "package bytes and asset_count must be non-zero",
        ));
    }
    if !record.world_hash_matches || !record.runtime_lock_verified {
        return Err(invalid_mcp_project(
            "package.readback",
            "world hash and runtime lock must be verified",
        ));
    }
    Ok(())
}

pub fn validate_project_state(state: &McpProjectState) -> Result<(), EngineError> {
    for record in &state.projects {
        validate_project_record(record)?;
    }
    for record in &state.packages {
        validate_package_record(record)?;
    }
    ensure_unique(
        "projects",
        state
            .projects
            .iter()
            .map(|record| record.project_id.as_str()),
    )?;
    ensure_unique(
        "playtests",
        state
            .playtests
            .iter()
            .map(|record| record.project_id.as_str()),
    )?;
    ensure_unique(
        "packages",
        state
            .packages
            .iter()
            .map(|record| record.package_id.as_str()),
    )?;
    Ok(())
}

pub fn validate_path(field: &str, path: &Path) -> Result<(), EngineError> {
    let value = path.display().to_string();
    validate_single_line(field, &value)
}

pub fn validate_single_line(field: &str, value: &str) -> Result<(), EngineError> {
    let value = value.trim();
    if value.is_empty() || value.chars().any(|ch| ch == '\r' || ch == '\n') {
        return Err(invalid_mcp_project(
            field,
            "value must be non-empty and single-line",
        ));
    }
    Ok(())
}

pub fn validate_id(field: &str, value: &str) -> Result<(), EngineError> {
    validate_single_line(field, value)?;
    if !value
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
    {
        return Err(invalid_mcp_project(
            field,
            "id must use ASCII letters, digits, underscore, hyphen, or dot",
        ));
    }
    Ok(())
}

fn validate_id_list(field: &str, values: &[String]) -> Result<(), EngineError> {
    if values.is_empty() {
        return Err(invalid_mcp_project(field, "at least one value is required"));
    }
    for value in values {
        validate_id(field, value)?;
    }
    ensure_unique(field, values.iter().map(String::as_str))
}

fn validate_sha256(field: &str, value: &str) -> Result<(), EngineError> {
    validate_single_line(field, value)?;
    if value.len() != 64 || !value.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return Err(invalid_mcp_project(
            field,
            "value must be a 64-character SHA-256 hex",
        ));
    }
    Ok(())
}

fn ensure_unique<'a>(
    field: &str,
    values: impl Iterator<Item = &'a str>,
) -> Result<(), EngineError> {
    let mut seen = std::collections::BTreeSet::new();
    for value in values {
        if !seen.insert(value) {
            return Err(invalid_mcp_project(
                field,
                format!("duplicate value {value}"),
            ));
        }
    }
    Ok(())
}
