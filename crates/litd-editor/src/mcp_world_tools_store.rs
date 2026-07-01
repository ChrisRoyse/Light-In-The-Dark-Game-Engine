use std::{fs, path::Path};

use litd_engine::EngineError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::history::{EditorDocument, stable_fingerprint};

use super::invalid_mcp_world;

pub const MCP_WORLD_LEDGER_SCHEMA: &str = "litd.mcp.world_tools.ledger.v1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpWorldDocumentReadback {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub document_fingerprint: String,
    pub document: EditorDocument,
    pub terrain_cell_count: usize,
    pub terrain_stamp_count: usize,
    pub object_count: usize,
    pub region_count: usize,
    pub pathing_override_count: usize,
    pub tile_pathing_rule_count: usize,
    pub start_location_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpWorldToolLedger {
    pub schema: String,
    pub issue: u32,
    pub ledger_id: String,
    pub source_of_truth: String,
    pub record_count: usize,
    pub records: Vec<McpWorldToolRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpWorldToolRecord {
    pub request_id: String,
    pub requested_by: String,
    pub tool_name: String,
    pub operation_id: String,
    pub document_path: String,
    pub document_sha256: String,
    pub document_bytes: u64,
    pub document_fingerprint: String,
    pub action_summary: String,
    pub terrain_cell_count: usize,
    pub terrain_stamp_count: usize,
    pub object_count: usize,
    pub region_count: usize,
    pub pathing_override_count: usize,
    pub start_location_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpWorldToolLedgerReadback {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub ledger: McpWorldToolLedger,
}

pub fn load_mcp_world_document_for_mutation(
    path: impl AsRef<Path>,
    initial_document: Option<EditorDocument>,
) -> Result<EditorDocument, EngineError> {
    let path = path.as_ref();
    validate_path("document_path", path)?;
    if path.exists() {
        return Ok(read_mcp_world_document(path)?.document);
    }
    let Some(document) = initial_document else {
        return Err(store_error(
            "document.missing",
            format!(
                "{} does not exist and no explicit initial_document was supplied",
                path.display()
            ),
        ));
    };
    document.validate()?;
    Ok(document)
}

pub fn write_mcp_world_document(
    path: impl AsRef<Path>,
    document: &EditorDocument,
) -> Result<McpWorldDocumentReadback, EngineError> {
    document.validate()?;
    let path = path.as_ref();
    validate_path("document_path", path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            store_error(
                "document.parent",
                format!("failed to create {}: {error}", parent.display()),
            )
        })?;
    }
    let bytes =
        serde_json::to_vec_pretty(document).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-world-document-json",
            reason: format!("serialize world MCP document: {error}"),
        })?;
    fs::write(path, &bytes).map_err(|error| {
        store_error(
            "document.write",
            format!("failed to write {}: {error}", path.display()),
        )
    })?;
    let readback = read_mcp_world_document(path)?;
    if readback.document != *document {
        return Err(store_error(
            "document.readback",
            format!("{} readback did not match written document", path.display()),
        ));
    }
    Ok(readback)
}

pub fn read_mcp_world_document(
    path: impl AsRef<Path>,
) -> Result<McpWorldDocumentReadback, EngineError> {
    let path = path.as_ref();
    validate_path("document_path", path)?;
    let bytes = fs::read(path).map_err(|error| {
        store_error(
            "document.read",
            format!("failed to read {}: {error}", path.display()),
        )
    })?;
    let document: EditorDocument =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-world-document-json",
            reason: format!("parse world MCP document {}: {error}", path.display()),
        })?;
    document.validate()?;
    Ok(readback_from_document(
        path,
        bytes.len() as u64,
        sha256_hex(&bytes),
        document,
    )?)
}

pub fn write_mcp_world_tool_ledger(
    path: impl AsRef<Path>,
    ledger_id: impl Into<String>,
    record: McpWorldToolRecord,
) -> Result<McpWorldToolLedgerReadback, EngineError> {
    let ledger = build_mcp_world_tool_ledger(ledger_id, vec![record])?;
    validate_mcp_world_tool_ledger(&ledger)?;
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
        serde_json::to_vec_pretty(&ledger).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-world-ledger-json",
            reason: format!("serialize world MCP ledger: {error}"),
        })?;
    fs::write(path, &bytes).map_err(|error| {
        store_error(
            "ledger.write",
            format!("failed to write {}: {error}", path.display()),
        )
    })?;
    let readback = read_mcp_world_tool_ledger(path)?;
    if readback.ledger != ledger {
        return Err(store_error(
            "ledger.readback",
            format!("{} readback did not match written ledger", path.display()),
        ));
    }
    Ok(readback)
}

pub fn read_mcp_world_tool_ledger(
    path: impl AsRef<Path>,
) -> Result<McpWorldToolLedgerReadback, EngineError> {
    let path = path.as_ref();
    validate_path("ledger_path", path)?;
    let bytes = fs::read(path).map_err(|error| {
        store_error(
            "ledger.read",
            format!("failed to read {}: {error}", path.display()),
        )
    })?;
    let ledger: McpWorldToolLedger =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-world-ledger-json",
            reason: format!("parse world MCP ledger {}: {error}", path.display()),
        })?;
    validate_mcp_world_tool_ledger(&ledger)?;
    Ok(McpWorldToolLedgerReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        ledger,
    })
}

pub fn validate_mcp_world_tool_ledger(ledger: &McpWorldToolLedger) -> Result<(), EngineError> {
    validate_single_line("ledger_id", &ledger.ledger_id)?;
    if ledger.schema != MCP_WORLD_LEDGER_SCHEMA
        || ledger.issue != 918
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

fn readback_from_document(
    path: &Path,
    bytes: u64,
    sha256: String,
    document: EditorDocument,
) -> Result<McpWorldDocumentReadback, EngineError> {
    let start_location_count = document
        .objects
        .values()
        .filter(|object| object.kind == "StartLocation")
        .count();
    Ok(McpWorldDocumentReadback {
        path: path.display().to_string(),
        bytes,
        sha256,
        document_fingerprint: stable_fingerprint(&document)?,
        terrain_cell_count: document.terrain_cells.len(),
        terrain_stamp_count: document.terrain_stamps.len(),
        object_count: document.objects.len(),
        region_count: document.regions.len(),
        pathing_override_count: document.terrain_pathing_overrides.len(),
        tile_pathing_rule_count: document.terrain_tile_pathing_rules.len(),
        start_location_count,
        document,
    })
}

fn build_mcp_world_tool_ledger(
    ledger_id: impl Into<String>,
    records: Vec<McpWorldToolRecord>,
) -> Result<McpWorldToolLedger, EngineError> {
    let ledger = McpWorldToolLedger {
        schema: MCP_WORLD_LEDGER_SCHEMA.to_string(),
        issue: 918,
        ledger_id: ledger_id.into(),
        source_of_truth: "MCP world tool ledger JSON + EditorDocument JSON".to_string(),
        record_count: records.len(),
        records,
    };
    validate_mcp_world_tool_ledger(&ledger)?;
    Ok(ledger)
}

fn validate_record(record: &McpWorldToolRecord) -> Result<(), EngineError> {
    validate_single_line("record.request_id", &record.request_id)?;
    validate_single_line("record.requested_by", &record.requested_by)?;
    validate_single_line("record.document_path", &record.document_path)?;
    validate_single_line("record.document_fingerprint", &record.document_fingerprint)?;
    validate_single_line("record.action_summary", &record.action_summary)?;
    if !record.tool_name.starts_with("litd.editor.world.")
        || !record.operation_id.starts_with("editor.world.")
        || record.document_sha256.len() != 64
        || record.document_bytes == 0
        || record.terrain_cell_count == 0
    {
        return Err(store_error(
            "record",
            "tool, document hash, bytes, and terrain counts must be concrete",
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
    invalid_mcp_world(format!("store.{}", field.into()), reason)
}
