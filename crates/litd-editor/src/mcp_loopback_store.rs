use litd_hash::sha256_hex;
use std::{collections::BTreeSet, path::Path};

use litd_engine::{
    EngineError,
    calyx_json_store::{CalyxJsonStoreSpec, read_calyx_json_bytes},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::history::stable_fingerprint;

use super::invalid_loopback;

pub const MCP_LOOPBACK_LEDGER_SCHEMA: &str = "litd.mcp.loopback.ledger.v1";
const MCP_LOOPBACK_VAULT_ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FC7";
const MCP_LOOPBACK_VAULT_PURPOSE: &[u8] = b"litd-mcp-loopback-issue1363";
const MCP_LOOPBACK_COLLECTION: &str = "litd_mcp_loopback";
const MCP_LOOPBACK_LEDGER_ROW: &[u8] = b"loopback/ledger/latest";
const MCP_LOOPBACK_LEDGER_COLUMN: &[u8] = b"ledger_json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpLoopbackCallLedger {
    pub schema: String,
    pub issue: u32,
    pub ledger_id: String,
    pub source_of_truth: String,
    pub record_count: usize,
    pub records: Vec<McpLoopbackCallRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpLoopbackCallRecord {
    pub jsonrpc_id: Value,
    pub tool_name: String,
    pub operation_id: String,
    pub source_module_id: String,
    pub source_issue: u32,
    pub capability_namespace: String,
    pub gui_route: String,
    pub readback_tool_name: String,
    pub request_id: String,
    pub requested_by: String,
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpLoopbackLedgerReadback {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub ledger_fingerprint: String,
    pub record_count: usize,
    pub ledger: McpLoopbackCallLedger,
}

pub fn read_mcp_loopback_ledger(
    path: impl AsRef<Path>,
) -> Result<McpLoopbackLedgerReadback, EngineError> {
    let path = path.as_ref();
    validate_path(path)?;
    let readback = read_calyx_json_bytes(&loopback_ledger_spec(path))
        .map_err(|error| store_error("ledger.read", error))?
        .ok_or_else(|| {
            store_error(
                "ledger.read",
                format!(
                    "missing Calyx Aster loopback ledger row at {}",
                    path.display()
                ),
            )
        })?;
    let bytes = readback.bytes;
    let ledger: McpLoopbackCallLedger =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-loopback-ledger-json",
            reason: format!("parse loopback ledger {}: {error}", path.display()),
        })?;
    validate_mcp_loopback_ledger(&ledger)?;
    Ok(McpLoopbackLedgerReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        ledger_fingerprint: stable_fingerprint(&ledger)?,
        record_count: ledger.record_count,
        ledger,
    })
}

pub fn validate_mcp_loopback_ledger(ledger: &McpLoopbackCallLedger) -> Result<(), EngineError> {
    if ledger.schema != MCP_LOOPBACK_LEDGER_SCHEMA
        || ledger.issue != 917
        || !crate::row_safe_ledger_id::is_row_safe_ledger_id(&ledger.ledger_id)
        || ledger.source_of_truth.trim().is_empty()
        || ledger.record_count != ledger.records.len()
        || ledger.records.is_empty()
    {
        return invalid_loopback("ledger", "schema, issue, and counts are invalid");
    }
    let mut request_ids = BTreeSet::new();
    for record in &ledger.records {
        validate_record(record)?;
        if !request_ids.insert(record.request_id.as_str()) {
            return invalid_loopback(
                "ledger.request_id",
                format!("duplicate request_id {}", record.request_id),
            );
        }
    }
    Ok(())
}

fn validate_record(record: &McpLoopbackCallRecord) -> Result<(), EngineError> {
    for (field, value) in [
        ("tool_name", record.tool_name.as_str()),
        ("operation_id", record.operation_id.as_str()),
        ("source_module_id", record.source_module_id.as_str()),
        ("capability_namespace", record.capability_namespace.as_str()),
        ("gui_route", record.gui_route.as_str()),
        ("readback_tool_name", record.readback_tool_name.as_str()),
        ("request_id", record.request_id.as_str()),
        ("requested_by", record.requested_by.as_str()),
    ] {
        if value.trim().is_empty() {
            return invalid_loopback(format!("record.{field}"), "value is required");
        }
    }
    if !record.tool_name.starts_with("litd.editor.")
        || !record.operation_id.starts_with("editor.")
        || !record.gui_route.starts_with("egui://editor.")
        || !record.readback_tool_name.starts_with("litd.editor.")
        || !record.payload.is_object()
    {
        return invalid_loopback("record.routes", "record routes or payload are invalid");
    }
    Ok(())
}

fn validate_path(path: &Path) -> Result<(), EngineError> {
    if path.as_os_str().is_empty() {
        return invalid_loopback("ledger_path", "ledger path must be non-empty");
    }
    Ok(())
}

fn loopback_ledger_spec(path: &Path) -> CalyxJsonStoreSpec<'_> {
    CalyxJsonStoreSpec {
        vault_dir: path,
        vault_id: MCP_LOOPBACK_VAULT_ID,
        purpose: MCP_LOOPBACK_VAULT_PURPOSE,
        collection: MCP_LOOPBACK_COLLECTION,
        row_key: MCP_LOOPBACK_LEDGER_ROW,
        column: MCP_LOOPBACK_LEDGER_COLUMN,
    }
}

fn store_error(field: impl Into<String>, error: impl std::fmt::Display) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.mcp_loopback.store.{}", field.into()),
        reason: error.to_string(),
    }
}
