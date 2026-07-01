use std::{collections::BTreeMap, fs, path::Path};

use litd_engine::EngineError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::history::{EditorDocument, stable_fingerprint};

use super::invalid_mcp_object;

pub const MCP_OBJECT_LEDGER_SCHEMA: &str = "litd.mcp.object_tools.ledger.v1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpObjectDocumentReadback {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub document_fingerprint: String,
    pub document: EditorDocument,
    pub object_count: usize,
    pub kind_counts: BTreeMap<String, usize>,
    pub unit_count: usize,
    pub hero_count: usize,
    pub ability_count: usize,
    pub item_count: usize,
    pub buff_count: usize,
    pub upgrade_count: usize,
    pub tech_count: usize,
    pub gameplay_table_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpObjectToolLedger {
    pub schema: String,
    pub issue: u32,
    pub ledger_id: String,
    pub source_of_truth: String,
    pub record_count: usize,
    pub records: Vec<McpObjectToolRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpObjectToolRecord {
    pub request_id: String,
    pub requested_by: String,
    pub tool_name: String,
    pub operation_id: String,
    pub document_path: String,
    pub document_sha256: String,
    pub document_bytes: u64,
    pub document_fingerprint: String,
    pub action_summary: String,
    pub affected_object_ids: Vec<String>,
    pub object_count: usize,
    pub unit_count: usize,
    pub hero_count: usize,
    pub ability_count: usize,
    pub item_count: usize,
    pub buff_count: usize,
    pub upgrade_count: usize,
    pub tech_count: usize,
    pub gameplay_table_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpObjectToolLedgerReadback {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub ledger: McpObjectToolLedger,
}

pub fn load_mcp_object_document_for_mutation(
    path: impl AsRef<Path>,
    initial_document: Option<EditorDocument>,
) -> Result<EditorDocument, EngineError> {
    let path = path.as_ref();
    validate_path("document_path", path)?;
    if path.exists() {
        return Ok(read_mcp_object_document(path)?.document);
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

pub fn write_mcp_object_document(
    path: impl AsRef<Path>,
    document: &EditorDocument,
) -> Result<McpObjectDocumentReadback, EngineError> {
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
            format: "mcp-object-document-json",
            reason: format!("serialize object MCP document: {error}"),
        })?;
    fs::write(path, &bytes).map_err(|error| {
        store_error(
            "document.write",
            format!("failed to write {}: {error}", path.display()),
        )
    })?;
    let readback = read_mcp_object_document(path)?;
    if readback.document != *document {
        return Err(store_error(
            "document.readback",
            format!("{} readback did not match written document", path.display()),
        ));
    }
    Ok(readback)
}

pub fn read_mcp_object_document(
    path: impl AsRef<Path>,
) -> Result<McpObjectDocumentReadback, EngineError> {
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
            format: "mcp-object-document-json",
            reason: format!("parse object MCP document {}: {error}", path.display()),
        })?;
    document.validate()?;
    Ok(readback_from_document(
        path,
        bytes.len() as u64,
        sha256_hex(&bytes),
        document,
    )?)
}

pub fn write_mcp_object_tool_ledger(
    path: impl AsRef<Path>,
    ledger_id: impl Into<String>,
    record: McpObjectToolRecord,
) -> Result<McpObjectToolLedgerReadback, EngineError> {
    let ledger = build_mcp_object_tool_ledger(ledger_id, vec![record])?;
    validate_mcp_object_tool_ledger(&ledger)?;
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
            format: "mcp-object-ledger-json",
            reason: format!("serialize object MCP ledger: {error}"),
        })?;
    fs::write(path, &bytes).map_err(|error| {
        store_error(
            "ledger.write",
            format!("failed to write {}: {error}", path.display()),
        )
    })?;
    let readback = read_mcp_object_tool_ledger(path)?;
    if readback.ledger != ledger {
        return Err(store_error(
            "ledger.readback",
            format!("{} readback did not match written ledger", path.display()),
        ));
    }
    Ok(readback)
}

pub fn read_mcp_object_tool_ledger(
    path: impl AsRef<Path>,
) -> Result<McpObjectToolLedgerReadback, EngineError> {
    let path = path.as_ref();
    validate_path("ledger_path", path)?;
    let bytes = fs::read(path).map_err(|error| {
        store_error(
            "ledger.read",
            format!("failed to read {}: {error}", path.display()),
        )
    })?;
    let ledger: McpObjectToolLedger =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-object-ledger-json",
            reason: format!("parse object MCP ledger {}: {error}", path.display()),
        })?;
    validate_mcp_object_tool_ledger(&ledger)?;
    Ok(McpObjectToolLedgerReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        ledger,
    })
}

pub fn validate_mcp_object_tool_ledger(ledger: &McpObjectToolLedger) -> Result<(), EngineError> {
    validate_single_line("ledger_id", &ledger.ledger_id)?;
    if ledger.schema != MCP_OBJECT_LEDGER_SCHEMA
        || ledger.issue != 919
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
) -> Result<McpObjectDocumentReadback, EngineError> {
    let mut kind_counts = BTreeMap::new();
    for object in document.objects.values() {
        *kind_counts.entry(object.kind.clone()).or_insert(0) += 1;
    }
    Ok(McpObjectDocumentReadback {
        path: path.display().to_string(),
        bytes,
        sha256,
        document_fingerprint: stable_fingerprint(&document)?,
        object_count: document.objects.len(),
        unit_count: count_kind(&kind_counts, "Unit"),
        hero_count: count_kind(&kind_counts, "Hero"),
        ability_count: count_kind(&kind_counts, "Ability"),
        item_count: count_kind(&kind_counts, "Item"),
        buff_count: count_kind(&kind_counts, "Buff"),
        upgrade_count: count_kind(&kind_counts, "Upgrade"),
        tech_count: count_kind(&kind_counts, "Tech"),
        gameplay_table_count: count_kind(&kind_counts, "GameplayTable"),
        kind_counts,
        document,
    })
}

fn build_mcp_object_tool_ledger(
    ledger_id: impl Into<String>,
    records: Vec<McpObjectToolRecord>,
) -> Result<McpObjectToolLedger, EngineError> {
    let ledger = McpObjectToolLedger {
        schema: MCP_OBJECT_LEDGER_SCHEMA.to_string(),
        issue: 919,
        ledger_id: ledger_id.into(),
        source_of_truth: "MCP object tool ledger JSON + EditorDocument JSON".to_string(),
        record_count: records.len(),
        records,
    };
    validate_mcp_object_tool_ledger(&ledger)?;
    Ok(ledger)
}

fn validate_record(record: &McpObjectToolRecord) -> Result<(), EngineError> {
    validate_single_line("record.request_id", &record.request_id)?;
    validate_single_line("record.requested_by", &record.requested_by)?;
    validate_single_line("record.document_path", &record.document_path)?;
    validate_single_line("record.document_fingerprint", &record.document_fingerprint)?;
    validate_single_line("record.action_summary", &record.action_summary)?;
    if !record.tool_name.starts_with("litd.editor.objects.")
        && !record.tool_name.starts_with("litd.editor.rpg.")
    {
        return Err(store_error(
            "record.tool_name",
            "unexpected object tool prefix",
        ));
    }
    if !(record.operation_id.starts_with("editor.objects.")
        || record.operation_id.starts_with("editor.rpg."))
        || record.document_sha256.len() != 64
        || record.document_bytes == 0
        || record.object_count == 0
        || record.affected_object_ids.is_empty()
    {
        return Err(store_error(
            "record",
            "operation, document hash, bytes, object count, and affected ids must be concrete",
        ));
    }
    for object_id in &record.affected_object_ids {
        validate_single_line("record.affected_object_id", object_id)?;
    }
    Ok(())
}

fn count_kind(counts: &BTreeMap<String, usize>, kind: &str) -> usize {
    counts.get(kind).copied().unwrap_or(0)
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
    invalid_mcp_object(format!("store.{}", field.into()), reason)
}
