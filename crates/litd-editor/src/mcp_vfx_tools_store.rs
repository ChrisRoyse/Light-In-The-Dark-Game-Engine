use std::{fs, path::Path};

use litd_engine::{
    EngineError,
    render::vfx::{VfxEffectDescriptor, VfxRenderCue, validate_effect_descriptor},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const VFX_MCP_LEDGER_SCHEMA: &str = "litd.mcp.vfx_tools.ledger.v1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpVfxToolLedger {
    pub schema: String,
    pub issue: u32,
    pub ledger_id: String,
    pub source_of_truth: String,
    pub record_count: usize,
    pub records: Vec<McpVfxToolRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpVfxToolRecord {
    pub request_id: String,
    pub requested_by: String,
    pub tool_name: String,
    pub operation_id: String,
    pub effect_id: String,
    pub prompt: Option<String>,
    pub descriptor: VfxEffectDescriptor,
    pub content_object_path: String,
    pub content_object_sha256: String,
    pub content_object_bytes: u64,
    pub cue: Option<VfxRenderCue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpVfxToolLedgerReadback {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub ledger: McpVfxToolLedger,
}

pub fn write_mcp_vfx_tool_ledger(
    path: impl AsRef<Path>,
    ledger: &McpVfxToolLedger,
) -> Result<McpVfxToolLedgerReadback, EngineError> {
    validate_mcp_vfx_tool_ledger(ledger)?;
    let path = path.as_ref();
    validate_path("ledger_path", path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            store_error(
                "ledger.parent",
                format!("failed to create {}: {error}", parent.display()),
            )
        })?;
    }
    let bytes =
        serde_json::to_vec_pretty(ledger).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-vfx-ledger-json",
            reason: format!("serialize VFX MCP ledger: {error}"),
        })?;
    fs::write(path, &bytes).map_err(|error| {
        store_error(
            "ledger.write",
            format!("failed to write {}: {error}", path.display()),
        )
    })?;
    let readback = read_mcp_vfx_tool_ledger(path)?;
    if readback.ledger != *ledger {
        return Err(store_error(
            "ledger.readback",
            format!("{} readback did not match written ledger", path.display()),
        ));
    }
    Ok(readback)
}

pub fn read_mcp_vfx_tool_ledger(
    path: impl AsRef<Path>,
) -> Result<McpVfxToolLedgerReadback, EngineError> {
    let path = path.as_ref();
    validate_path("ledger_path", path)?;
    let bytes = fs::read(path).map_err(|error| {
        store_error(
            "ledger.read",
            format!("failed to read {}: {error}", path.display()),
        )
    })?;
    let ledger: McpVfxToolLedger =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-vfx-ledger-json",
            reason: format!("parse VFX MCP ledger {}: {error}", path.display()),
        })?;
    validate_mcp_vfx_tool_ledger(&ledger)?;
    Ok(McpVfxToolLedgerReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        ledger,
    })
}

pub fn build_mcp_vfx_tool_ledger(
    ledger_id: impl Into<String>,
    records: Vec<McpVfxToolRecord>,
) -> Result<McpVfxToolLedger, EngineError> {
    let ledger = McpVfxToolLedger {
        schema: VFX_MCP_LEDGER_SCHEMA.to_string(),
        issue: 922,
        ledger_id: ledger_id.into(),
        source_of_truth: "MCP VFX tool ledger JSON + content-addressed VFX object bytes"
            .to_string(),
        record_count: records.len(),
        records,
    };
    validate_mcp_vfx_tool_ledger(&ledger)?;
    Ok(ledger)
}

pub fn validate_mcp_vfx_tool_ledger(ledger: &McpVfxToolLedger) -> Result<(), EngineError> {
    validate_single_line("ledger_id", &ledger.ledger_id)?;
    if ledger.schema != VFX_MCP_LEDGER_SCHEMA
        || ledger.issue != 922
        || ledger.record_count == 0
        || ledger.record_count != ledger.records.len()
    {
        return Err(store_error(
            "ledger",
            "schema, issue, and record count are invalid",
        ));
    }
    for record in &ledger.records {
        validate_record(record)?;
    }
    Ok(())
}

fn validate_record(record: &McpVfxToolRecord) -> Result<(), EngineError> {
    validate_single_line("record.request_id", &record.request_id)?;
    validate_single_line("record.requested_by", &record.requested_by)?;
    if !record.tool_name.starts_with("litd.engine.vfx.")
        || !record.operation_id.starts_with("engine.vfx.")
        || record.effect_id != record.descriptor.effect_id
        || record.content_object_sha256 != validate_effect_descriptor(&record.descriptor)?
        || record.content_object_bytes != record.descriptor.size
        || record.content_object_path.trim().is_empty()
    {
        return Err(store_error(
            "record",
            "tool, descriptor, and content-object readback must agree",
        ));
    }
    if let Some(cue) = &record.cue
        && cue.effect != record.descriptor
    {
        return Err(store_error(
            "record.cue",
            "attached cue descriptor must match ledger descriptor",
        ));
    }
    Ok(())
}

fn validate_single_line(field: &str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty() || value.contains(['\n', '\r', '\t']) {
        return Err(store_error(
            field,
            "value must be non-empty single-line text",
        ));
    }
    Ok(())
}

fn validate_path(field: &str, path: &Path) -> Result<(), EngineError> {
    if path.as_os_str().is_empty() {
        return Err(store_error(field, "path must be non-empty"));
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn store_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    let field = format!("editor.mcp_vfx_tools.store.{}", field.into());
    let reason = reason.into();
    tracing::error!(
        target: "litd_editor::mcp_vfx_tools::store",
        field = %field,
        reason = %reason,
        "invalid VFX MCP tool ledger"
    );
    EngineError::UiRenderInvalidConfig { field, reason }
}
