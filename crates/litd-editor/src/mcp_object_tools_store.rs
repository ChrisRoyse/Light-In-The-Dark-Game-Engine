use litd_hash::sha256_hex;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use calyx_aster::{
    cf::{ColumnFamily, base_key},
    vault::AsterVault,
    vault::encode,
};
use calyx_core::{
    CxId, Input, LedgerRef, Modality, Panel, SlotId, SlotShape, SlotState, SystemClock, VaultId,
};
use calyx_loom::{
    AgreementDriftTracker, ReactiveEngine, ReactiveRowKind, ReactiveSignalSet, TriggerCondition,
    decode_audit_entry, decode_trigger_fired, reactive_row_key,
};
use calyx_registry::{VaultPanelState, code_default, materialize_panel_template};
use litd_engine::EngineError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::history::{EditorDocument, EditorObject, stable_fingerprint};

use super::invalid_mcp_object;

pub const MCP_OBJECT_LEDGER_SCHEMA: &str = "litd.mcp.object_tools.ledger.v1";

const OBJECT_STORE_VAULT_ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAY";
const OBJECT_STORE_VAULT_PURPOSE: &[u8] = b"litd-editor-object-tools-issue1358";
const DOCUMENT_KEY: &[u8] = b"mcp/object/document/latest";
const OBJECT_ROW_PREFIX: &[u8] = b"mcp/object/entity/";
const LEDGER_LATEST_KEY: &[u8] = b"mcp/object/ledger/latest";
const LEDGER_ROW_PREFIX: &[u8] = b"mcp/object/ledger/by-id/";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpObjectDocumentReadback {
    pub path: String,
    pub vault_dir: String,
    pub cf: String,
    pub key_hex: String,
    pub seq: u64,
    pub graph_rows: usize,
    pub typed_object_rows: usize,
    pub constellation_rows: usize,
    pub structured_ingest_cx_ids: Vec<String>,
    pub structured_ingest_ledger_seq: Option<u64>,
    pub structured_ingest_ledger_hash: Option<String>,
    pub reactive_audit_rows: usize,
    pub reactive_fired_rows: usize,
    pub reactive_notifications: Vec<McpObjectReactiveNotification>,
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
pub struct McpObjectReactiveNotification {
    pub trigger_id: String,
    pub cx_id: String,
    pub fired_at: u64,
    pub ledger_seq: u64,
    pub ledger_hash: String,
    pub condition: serde_json::Value,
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
    pub vault_dir: String,
    pub cf: String,
    pub key_hex: String,
    pub seq: u64,
    pub graph_rows: usize,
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
    if object_document_exists(path)? {
        return Ok(read_mcp_object_document(path)?.document);
    }
    let Some(document) = initial_document else {
        return Err(store_error(
            "document.missing",
            format!(
                "{} does not exist in Calyx Aster and no explicit initial_document was supplied",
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
    let bytes =
        serde_json::to_vec_pretty(document).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-object-document-aster",
            reason: format!("serialize object MCP document: {error}"),
        })?;
    let store = McpObjectAsterStore::new(path);
    let structured_ingest = store.ingest_object_constellations(document)?;
    store.put_document_bytes(document, &bytes, structured_ingest)?;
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
    let read = McpObjectAsterStore::new(path).read_document_bytes()?;
    let document: EditorDocument =
        serde_json::from_slice(&read.bytes).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-object-document-aster",
            reason: format!(
                "parse object MCP document from Aster {}: {error}",
                path.display()
            ),
        })?;
    document.validate()?;
    readback_from_document(path, &read, document)
}

pub fn write_mcp_object_tool_ledger(
    path: impl AsRef<Path>,
    ledger_id: impl Into<String>,
    record: McpObjectToolRecord,
) -> Result<McpObjectToolLedgerReadback, EngineError> {
    let path = path.as_ref();
    validate_path("ledger_path", path)?;
    let ledger_id = ledger_id.into();
    // Append to the existing ledger instead of overwriting it (#1521, same fix as #1490):
    // read the current records, reject a ledger_id mismatch, push the new record, rebuild.
    let store = McpObjectAsterStore::new(path);
    let mut records = match store.read_latest_ledger_bytes_optional()? {
        Some(read) => {
            let existing: McpObjectToolLedger = serde_json::from_slice(&read.bytes).map_err(
                |error| EngineError::SerializationFailed {
                    format: "mcp-object-ledger-aster",
                    reason: format!("parse object MCP ledger from Aster {}: {error}", path.display()),
                },
            )?;
            validate_mcp_object_tool_ledger(&existing)?;
            if existing.ledger_id != ledger_id {
                return Err(store_error(
                    "ledger.ledger_id",
                    format!(
                        "ledger_id mismatch: existing {}, requested {ledger_id}",
                        existing.ledger_id
                    ),
                ));
            }
            existing.records
        }
        None => Vec::new(),
    };
    records.push(record);
    let ledger = build_mcp_object_tool_ledger(ledger_id, records)?;
    let bytes =
        serde_json::to_vec_pretty(&ledger).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-object-ledger-aster",
            reason: format!("serialize object MCP ledger: {error}"),
        })?;
    store.put_ledger_bytes(&ledger.ledger_id, &bytes)?;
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
    let read = McpObjectAsterStore::new(path).read_latest_ledger_bytes()?;
    let ledger: McpObjectToolLedger =
        serde_json::from_slice(&read.bytes).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-object-ledger-aster",
            reason: format!(
                "parse object MCP ledger from Aster {}: {error}",
                path.display()
            ),
        })?;
    validate_mcp_object_tool_ledger(&ledger)?;
    Ok(McpObjectToolLedgerReadback {
        path: path.display().to_string(),
        vault_dir: read.vault_dir,
        cf: read.cf,
        key_hex: read.key_hex,
        seq: read.seq,
        graph_rows: read.graph_rows,
        bytes: read.bytes.len() as u64,
        sha256: sha256_hex(&read.bytes),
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
    read: &AsterObjectRead,
    document: EditorDocument,
) -> Result<McpObjectDocumentReadback, EngineError> {
    let mut kind_counts = BTreeMap::new();
    for object in document.objects.values() {
        *kind_counts.entry(object.kind.clone()).or_insert(0) += 1;
    }
    Ok(McpObjectDocumentReadback {
        path: path.display().to_string(),
        vault_dir: read.vault_dir.clone(),
        cf: read.cf.clone(),
        key_hex: read.key_hex.clone(),
        seq: read.seq,
        graph_rows: read.graph_rows,
        typed_object_rows: read.typed_object_rows,
        constellation_rows: read.constellation_rows,
        structured_ingest_cx_ids: read.structured_ingest_cx_ids.clone(),
        structured_ingest_ledger_seq: read
            .structured_ingest_ledger_ref
            .as_ref()
            .map(|ledger_ref| ledger_ref.seq),
        structured_ingest_ledger_hash: read
            .structured_ingest_ledger_ref
            .as_ref()
            .map(|ledger_ref| hex(&ledger_ref.hash)),
        reactive_audit_rows: read.reactive_audit_rows,
        reactive_fired_rows: read.reactive_fired_rows,
        reactive_notifications: read.reactive_notifications.clone(),
        bytes: read.bytes.len() as u64,
        sha256: sha256_hex(&read.bytes),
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
        source_of_truth: "Calyx Aster Graph CF object tool ledger rows".to_string(),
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

fn editor_reactive_drift_slot(panel: &Panel) -> Result<SlotId, EngineError> {
    panel
        .slots
        .iter()
        .find(|slot| {
            slot.state == SlotState::Active
                && slot.modality == Modality::Code
                && matches!(slot.shape, SlotShape::Dense(_))
                && !slot.retrieval_only
        })
        .map(|slot| slot.slot_id)
        .ok_or_else(|| {
            store_error(
                "document.reactive.slot",
                "object ingest panel has no active dense code slot for DriftDetected notifications",
            )
        })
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
    if path.is_file() {
        return Err(store_error(
            field,
            format!(
                "{} is a file; object/gameplay state must be a Calyx Aster vault directory",
                path.display()
            ),
        ));
    }
    Ok(())
}

fn store_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    invalid_mcp_object(format!("store.{}", field.into()), reason)
}

#[derive(Debug, Clone, PartialEq)]
struct AsterObjectRead {
    vault_dir: String,
    cf: String,
    key_hex: String,
    seq: u64,
    graph_rows: usize,
    typed_object_rows: usize,
    constellation_rows: usize,
    structured_ingest_cx_ids: Vec<String>,
    structured_ingest_ledger_ref: Option<LedgerRef>,
    reactive_audit_rows: usize,
    reactive_fired_rows: usize,
    reactive_notifications: Vec<McpObjectReactiveNotification>,
    bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AsterLedgerRead {
    vault_dir: String,
    cf: String,
    key_hex: String,
    seq: u64,
    graph_rows: usize,
    bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StructuredObjectIngestReadback {
    cx_ids: Vec<String>,
    ledger_ref: Option<LedgerRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct McpObjectAsterStore {
    vault_dir: PathBuf,
}

impl McpObjectAsterStore {
    fn new(vault_dir: impl Into<PathBuf>) -> Self {
        Self {
            vault_dir: vault_dir.into(),
        }
    }

    fn put_document_bytes(
        &self,
        document: &EditorDocument,
        bytes: &[u8],
        structured_ingest: StructuredObjectIngestReadback,
    ) -> Result<AsterObjectRead, EngineError> {
        if bytes.is_empty() {
            return Err(store_error(
                "document.payload",
                "object document payload must be non-empty",
            ));
        }
        let vault = self.open_vault()?;
        let mut rows = Vec::with_capacity(document.objects.len() + 1);
        rows.push((ColumnFamily::Graph, DOCUMENT_KEY.to_vec(), bytes.to_vec()));
        for object in document.objects.values() {
            let row_bytes =
                serde_json::to_vec(object).map_err(|error| EngineError::SerializationFailed {
                    format: "mcp-object-row-aster",
                    reason: format!("serialize typed object row {}: {error}", object.id),
                })?;
            rows.push((ColumnFamily::Graph, object_row_key(object), row_bytes));
        }
        let seq = vault
            .write_cf_batch(rows)
            .map_err(|error| store_error("document.aster.put", error.to_string()))?;
        vault
            .flush()
            .map_err(|error| store_error("document.aster.flush", error.to_string()))?;
        self.read_document_bytes_at(seq, Some(structured_ingest))
    }

    fn read_document_bytes(&self) -> Result<AsterObjectRead, EngineError> {
        let vault = self.open_vault()?;
        self.read_document_bytes_at(vault.latest_seq(), None)
    }

    fn read_document_bytes_at(
        &self,
        seq: u64,
        structured_ingest: Option<StructuredObjectIngestReadback>,
    ) -> Result<AsterObjectRead, EngineError> {
        let vault = self.open_vault()?;
        let value = vault
            .read_cf_at(seq, ColumnFamily::Graph, DOCUMENT_KEY)
            .map_err(|error| store_error("document.aster.get", error.to_string()))?
            .ok_or_else(|| {
                store_error(
                    "document.aster.get",
                    "object document row missing from Aster Graph CF",
                )
            })?;
        let graph_rows = vault
            .scan_cf_at(seq, ColumnFamily::Graph)
            .map_err(|error| store_error("document.aster.graph_scan", error.to_string()))?;
        let base_read = self.read_base_rows_at(&vault, seq)?;
        let reactive = self.read_reactive_rows_at(&vault, seq)?;
        let structured_ingest_cx_ids = structured_ingest
            .as_ref()
            .map(|ingest| ingest.cx_ids.clone())
            .unwrap_or(base_read.cx_ids);
        let structured_ingest_ledger_ref = match &structured_ingest {
            Some(ingest) => ingest.ledger_ref.clone(),
            None => base_read.latest_ledger_ref,
        };
        Ok(AsterObjectRead {
            vault_dir: self.vault_dir.display().to_string(),
            cf: ColumnFamily::Graph.name().to_string(),
            key_hex: hex(DOCUMENT_KEY),
            seq,
            graph_rows: graph_rows.len(),
            typed_object_rows: graph_rows
                .iter()
                .filter(|(key, _)| key.starts_with(OBJECT_ROW_PREFIX))
                .count(),
            constellation_rows: base_read.rows,
            structured_ingest_cx_ids,
            structured_ingest_ledger_ref,
            reactive_audit_rows: reactive.audit_rows,
            reactive_fired_rows: reactive.fired_rows,
            reactive_notifications: reactive.notifications,
            bytes: value,
        })
    }

    fn put_ledger_bytes(
        &self,
        ledger_id: &str,
        bytes: &[u8],
    ) -> Result<AsterLedgerRead, EngineError> {
        validate_single_line("ledger_id", ledger_id)?;
        if bytes.is_empty() {
            return Err(store_error(
                "ledger.payload",
                "object ledger payload must be non-empty",
            ));
        }
        let vault = self.open_vault()?;
        let seq = vault
            .write_cf_batch([
                (
                    ColumnFamily::Graph,
                    LEDGER_LATEST_KEY.to_vec(),
                    bytes.to_vec(),
                ),
                (
                    ColumnFamily::Graph,
                    ledger_row_key(ledger_id),
                    bytes.to_vec(),
                ),
            ])
            .map_err(|error| store_error("ledger.aster.put", error.to_string()))?;
        vault
            .flush()
            .map_err(|error| store_error("ledger.aster.flush", error.to_string()))?;
        self.read_latest_ledger_bytes_at(seq)
    }

    fn read_latest_ledger_bytes(&self) -> Result<AsterLedgerRead, EngineError> {
        let vault = self.open_vault()?;
        self.read_latest_ledger_bytes_at(vault.latest_seq())
    }

    /// Read the latest ledger row, or `Ok(None)` when no ledger has been written yet.
    /// Used by the append path (#1521) so the first write starts a fresh ledger and every
    /// later write accumulates instead of overwriting.
    fn read_latest_ledger_bytes_optional(&self) -> Result<Option<AsterLedgerRead>, EngineError> {
        let vault = self.open_vault()?;
        let seq = vault.latest_seq();
        let value = vault
            .read_cf_at(seq, ColumnFamily::Graph, LEDGER_LATEST_KEY)
            .map_err(|error| store_error("ledger.aster.get", error.to_string()))?;
        let Some(value) = value else {
            return Ok(None);
        };
        let graph_rows = vault
            .scan_cf_at(seq, ColumnFamily::Graph)
            .map_err(|error| store_error("ledger.aster.graph_scan", error.to_string()))?;
        Ok(Some(AsterLedgerRead {
            vault_dir: self.vault_dir.display().to_string(),
            cf: ColumnFamily::Graph.name().to_string(),
            key_hex: hex(LEDGER_LATEST_KEY),
            seq,
            graph_rows: graph_rows.len(),
            bytes: value,
        }))
    }

    fn read_latest_ledger_bytes_at(&self, seq: u64) -> Result<AsterLedgerRead, EngineError> {
        let vault = self.open_vault()?;
        let value = vault
            .read_cf_at(seq, ColumnFamily::Graph, LEDGER_LATEST_KEY)
            .map_err(|error| store_error("ledger.aster.get", error.to_string()))?
            .ok_or_else(|| {
                store_error(
                    "ledger.aster.get",
                    "object ledger row missing from Aster Graph CF",
                )
            })?;
        let graph_rows = vault
            .scan_cf_at(seq, ColumnFamily::Graph)
            .map_err(|error| store_error("ledger.aster.graph_scan", error.to_string()))?;
        Ok(AsterLedgerRead {
            vault_dir: self.vault_dir.display().to_string(),
            cf: ColumnFamily::Graph.name().to_string(),
            key_hex: hex(LEDGER_LATEST_KEY),
            seq,
            graph_rows: graph_rows.len(),
            bytes: value,
        })
    }

    fn ingest_object_constellations(
        &self,
        document: &EditorDocument,
    ) -> Result<StructuredObjectIngestReadback, EngineError> {
        let records = object_records(document)?;
        let template = code_default();
        let materialized = materialize_panel_template(&template, 1_358)
            .map_err(|error| store_error("document.structured_panel", error.to_string()))?;
        let state = VaultPanelState {
            panel: materialized.panel,
            registry: materialized.registry,
            registry_snapshot: None,
        };
        let drift_slot = editor_reactive_drift_slot(&state.panel)?;
        let vault = self.open_vault()?;
        let snapshot = vault.latest_seq();
        let mut document_ids = Vec::with_capacity(records.len());
        let mut staged_ids = Vec::new();
        let mut staged_seen = BTreeSet::new();
        let mut staged = Vec::new();
        for record in records {
            let input = record.to_input()?;
            let cx_id = vault.cx_id_for_input(&input.bytes, state.panel.version);
            let exists = vault
                .read_cf_at(snapshot, ColumnFamily::Base, &base_key(cx_id))
                .map_err(|error| store_error("document.aster.base_get", error.to_string()))?
                .is_some();
            document_ids.push(cx_id);
            if exists || !staged_seen.insert(cx_id) {
                continue;
            }
            let constellation =
                calyx_registry::measure::measure_constellation(&vault, &state, input, 1_358_000)
                    .map_err(|error| {
                        store_error("document.structured_ingest", error.to_string())
                    })?;
            if constellation
                .slots
                .values()
                .all(|vector| vector.is_absent())
            {
                return Err(store_error(
                    "document.structured_ingest",
                    "object ingest panel produced only absent slot vectors",
                ));
            }
            staged_ids.push(cx_id);
            staged.push(constellation);
        }
        if !staged.is_empty() {
            vault
                .put_batch(staged)
                .map_err(|error| store_error("document.structured_ingest", error.to_string()))?;
        }
        let read_seq = vault.latest_seq();
        let ledger_ref = self.latest_ledger_ref_for_cx_ids(&vault, read_seq, &document_ids)?;
        if let Some(ledger_ref) = ledger_ref.clone().filter(|_| !staged_ids.is_empty()) {
            self.evaluate_reactive_notifications(&vault, drift_slot, &staged_ids, ledger_ref)?;
        }
        vault
            .flush()
            .map_err(|error| store_error("document.aster.flush", error.to_string()))?;
        Ok(StructuredObjectIngestReadback {
            cx_ids: document_ids.iter().map(ToString::to_string).collect(),
            ledger_ref,
        })
    }

    fn latest_ledger_ref_for_cx_ids(
        &self,
        vault: &AsterVault<SystemClock>,
        seq: u64,
        cx_ids: &[calyx_core::CxId],
    ) -> Result<Option<LedgerRef>, EngineError> {
        let mut latest_ledger_ref: Option<LedgerRef> = None;
        for cx_id in cx_ids {
            let Some(value) = vault
                .read_cf_at(seq, ColumnFamily::Base, &base_key(*cx_id))
                .map_err(|error| store_error("document.aster.base_get", error.to_string()))?
            else {
                return Err(store_error(
                    "document.aster.base_get",
                    format!("structured object CxId {cx_id} missing from Base CF"),
                ));
            };
            let constellation = encode::decode_constellation_base(&value)
                .map_err(|error| store_error("document.aster.base_decode", error.to_string()))?;
            if latest_ledger_ref
                .as_ref()
                .map(|ledger_ref| constellation.provenance.seq > ledger_ref.seq)
                .unwrap_or(true)
            {
                latest_ledger_ref = Some(constellation.provenance);
            }
        }
        Ok(latest_ledger_ref)
    }

    fn evaluate_reactive_notifications(
        &self,
        vault: &AsterVault<SystemClock>,
        drift_slot: SlotId,
        cx_ids: &[CxId],
        ledger_ref: LedgerRef,
    ) -> Result<(), EngineError> {
        let tracker = AgreementDriftTracker::new();
        let mut engine = ReactiveEngine::new(Arc::new(SystemClock));
        engine
            .register(
                TriggerCondition::DriftDetected {
                    slot: drift_slot,
                    drift_threshold: f32::EPSILON,
                },
                Some("litd-editor-object-tools".to_string()),
            )
            .map_err(|error| store_error("document.reactive.register", error.to_string()))?;
        for cx_id in cx_ids {
            let signals = ReactiveSignalSet::new(vault).with_agreement_drift(*cx_id, &tracker);
            engine
                .evaluate_post_ingest_durable(vault, *cx_id, ledger_ref.clone(), &signals)
                .map_err(|error| store_error("document.reactive.evaluate", error.to_string()))?;
        }
        Ok(())
    }

    fn read_base_rows_at(
        &self,
        vault: &AsterVault<SystemClock>,
        seq: u64,
    ) -> Result<AsterBaseRead, EngineError> {
        let mut rows = 0usize;
        let mut cx_ids = Vec::new();
        let mut latest_ledger_ref: Option<LedgerRef> = None;
        for (_, value) in vault
            .scan_cf_at(seq, ColumnFamily::Base)
            .map_err(|error| store_error("document.aster.base_scan", error.to_string()))?
        {
            let constellation = encode::decode_constellation_base(&value)
                .map_err(|error| store_error("document.aster.base_decode", error.to_string()))?;
            rows += 1;
            cx_ids.push(constellation.cx_id.to_string());
            if latest_ledger_ref
                .as_ref()
                .map(|ledger_ref| constellation.provenance.seq > ledger_ref.seq)
                .unwrap_or(true)
            {
                latest_ledger_ref = Some(constellation.provenance);
            }
        }
        cx_ids.sort();
        Ok(AsterBaseRead {
            rows,
            cx_ids,
            latest_ledger_ref,
        })
    }

    fn read_reactive_rows_at(
        &self,
        vault: &AsterVault<SystemClock>,
        seq: u64,
    ) -> Result<AsterReactiveRead, EngineError> {
        let mut audit_rows = 0usize;
        let mut notifications = Vec::new();
        for (key, value) in vault
            .scan_cf_at(seq, ColumnFamily::Reactive)
            .map_err(|error| store_error("document.aster.reactive_scan", error.to_string()))?
        {
            match reactive_row_key(&key)
                .map_err(|error| store_error("document.reactive.key", error.to_string()))?
                .kind
            {
                ReactiveRowKind::Audit => {
                    decode_audit_entry(&value).map_err(|error| {
                        store_error("document.reactive.audit", error.to_string())
                    })?;
                    audit_rows += 1;
                }
                ReactiveRowKind::Fired => {
                    let event = decode_trigger_fired(&value).map_err(|error| {
                        store_error("document.reactive.fired", error.to_string())
                    })?;
                    notifications.push(McpObjectReactiveNotification {
                        trigger_id: event.trigger_id.to_string(),
                        cx_id: event.cx_id.to_string(),
                        fired_at: event.fired_at,
                        ledger_seq: event.ledger_ref.seq,
                        ledger_hash: hex(&event.ledger_ref.hash),
                        condition: serde_json::to_value(&event.condition_snapshot).map_err(
                            |error| EngineError::SerializationFailed {
                                format: "mcp-object-reactive-condition",
                                reason: format!("serialize reactive condition: {error}"),
                            },
                        )?,
                    });
                }
            }
        }
        notifications.sort_by(|left, right| {
            left.ledger_seq
                .cmp(&right.ledger_seq)
                .then_with(|| left.trigger_id.cmp(&right.trigger_id))
                .then_with(|| left.cx_id.cmp(&right.cx_id))
        });
        Ok(AsterReactiveRead {
            audit_rows,
            fired_rows: notifications.len(),
            notifications,
        })
    }

    fn open_vault(&self) -> Result<AsterVault<SystemClock>, EngineError> {
        let vault_id = OBJECT_STORE_VAULT_ID
            .parse::<VaultId>()
            .map_err(|error| store_error("aster.vault_id", error.to_string()))?;
        AsterVault::open(
            &self.vault_dir,
            vault_id,
            OBJECT_STORE_VAULT_PURPOSE.to_vec(),
            Default::default(),
        )
        .map_err(|error| store_error("aster.open", error.to_string()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AsterBaseRead {
    rows: usize,
    cx_ids: Vec<String>,
    latest_ledger_ref: Option<LedgerRef>,
}

#[derive(Debug, Clone, PartialEq)]
struct AsterReactiveRead {
    audit_rows: usize,
    fired_rows: usize,
    notifications: Vec<McpObjectReactiveNotification>,
}

fn object_document_exists(path: &Path) -> Result<bool, EngineError> {
    validate_path("document_path", path)?;
    if !path.exists() {
        return Ok(false);
    }
    let store = McpObjectAsterStore::new(path);
    let vault = store.open_vault()?;
    vault
        .read_cf_at(vault.latest_seq(), ColumnFamily::Graph, DOCUMENT_KEY)
        .map(|value| value.is_some())
        .map_err(|error| store_error("document.aster.get", error.to_string()))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct ObjectStructuredRecord {
    entity_type: String,
    fields: BTreeMap<String, ObjectStructuredValue>,
}

impl ObjectStructuredRecord {
    fn new(
        entity_type: impl Into<String>,
        fields: BTreeMap<String, ObjectStructuredValue>,
    ) -> Result<Self, EngineError> {
        let entity_type = entity_type.into();
        validate_single_line("document.structured_record.entity_type", &entity_type)?;
        if fields.is_empty() {
            return Err(store_error(
                "document.structured_record",
                "object record must contain at least one field",
            ));
        }
        if !matches!(
            fields.get("object_id"),
            Some(ObjectStructuredValue::Text(value)) if !value.trim().is_empty()
        ) {
            return Err(store_error(
                "document.structured_record.object_id",
                "object record must include a non-empty object_id text field",
            ));
        }
        Ok(Self {
            entity_type,
            fields,
        })
    }

    fn to_input(&self) -> Result<Input, EngineError> {
        let bytes = serde_json::to_vec(self).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-object-calyx-record",
            reason: format!("serialize object record for Calyx ingest: {error}"),
        })?;
        Ok(Input::new(Modality::Code, bytes)
            .with_pointer(format!("litd://editor/object/{}", self.object_id())))
    }

    fn object_id(&self) -> &str {
        match self.fields.get("object_id") {
            Some(ObjectStructuredValue::Text(value)) => value,
            _ => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ObjectStructuredValue {
    Text(String),
    F64(f64),
    I64(i64),
}

fn object_records(document: &EditorDocument) -> Result<Vec<ObjectStructuredRecord>, EngineError> {
    if document.objects.is_empty() {
        return Err(store_error(
            "document.objects",
            "object document must contain at least one object for Calyx ingest",
        ));
    }
    let records = document
        .objects
        .values()
        .filter(|object| object.kind != "World")
        .map(object_record_fields)
        .collect::<Result<Vec<_>, _>>()?;
    if records.is_empty() {
        return Err(store_error(
            "document.objects",
            "object document must contain at least one supported gameplay object for Calyx ingest",
        ));
    }
    Ok(records)
}

fn object_record_fields(object: &EditorObject) -> Result<ObjectStructuredRecord, EngineError> {
    let mut fields = BTreeMap::new();
    fields.insert(
        "object_id".to_string(),
        ObjectStructuredValue::Text(object.id.clone()),
    );
    fields.insert(
        "kind".to_string(),
        ObjectStructuredValue::Text(canonical_structured_object_kind(object)?),
    );
    fields.insert(
        "display_name".to_string(),
        ObjectStructuredValue::Text(
            object
                .properties
                .get("object.display_name")
                .cloned()
                .unwrap_or_else(|| object.id.clone()),
        ),
    );
    fields.insert(
        "stats".to_string(),
        ObjectStructuredValue::Text(stats_signature(object)),
    );
    fields.insert(
        "cost".to_string(),
        ObjectStructuredValue::F64(object_cost(object)),
    );
    fields.insert(
        "tech_tree_refs".to_string(),
        ObjectStructuredValue::Text(tech_refs_signature(object)),
    );
    fields.insert(
        "spawn_time".to_string(),
        ObjectStructuredValue::I64(object_spawn_time(object)?),
    );
    ObjectStructuredRecord::new("game_object", fields)
}

fn canonical_structured_object_kind(object: &EditorObject) -> Result<String, EngineError> {
    let canonical = match object.kind.as_str() {
        "Unit" | "Hero" | "Destructible" | "Doodad" => "unit",
        "Item" => "item",
        "Ability" | "Buff" => "ability",
        "Upgrade" | "Tech" | "GameplayConstant" | "GameplayTable" => "upgrade",
        other => {
            return Err(store_error(
                "document.structured_kind",
                format!(
                    "object {} kind {other} cannot be represented by Calyx structured object buckets [unit,item,ability,upgrade]",
                    object.id
                ),
            ));
        }
    };
    Ok(canonical.to_string())
}

fn stats_signature(object: &EditorObject) -> String {
    let stats = object
        .properties
        .iter()
        .filter(|(key, _)| {
            key.starts_with("stats.") || key.starts_with("combat.") || key.starts_with("ability.")
        })
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>();
    if stats.is_empty() {
        "none".to_string()
    } else {
        stats.join("|")
    }
}

fn object_cost(object: &EditorObject) -> f64 {
    object
        .properties
        .iter()
        .find_map(|(key, value)| {
            (key.contains("cost") || key.contains("gold") || key.contains("lumber"))
                .then(|| value.parse::<f64>().ok())
                .flatten()
        })
        .unwrap_or(0.0)
}

fn tech_refs_signature(object: &EditorObject) -> String {
    let refs = object
        .properties
        .iter()
        .filter(|(key, _)| key.contains("tech") || key.contains("requires"))
        .flat_map(|(_, value)| {
            value
                .split(['|', ',', ';', ' '])
                .map(str::trim)
                .filter(|value| !value.is_empty() && *value != "none")
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    refs.join("|")
}

fn object_spawn_time(object: &EditorObject) -> Result<i64, EngineError> {
    const BASE_SPAWN_TIME: i64 = 1_358_000;
    const SPAWN_TIME_RANGE_SECS: u64 = 10_000_000;
    if let Some(value) = object
        .properties
        .get("spawn_time")
        .or_else(|| object.properties.get("object.spawn_time"))
        .or_else(|| object.properties.get("temporal.spawn_time"))
    {
        return value.parse::<i64>().map_err(|error| {
            store_error(
                "document.structured_spawn_time",
                format!(
                    "object {} spawn_time is not an i64 Unix-seconds value: {error}",
                    object.id
                ),
            )
        });
    }
    let digest = Sha256::digest(object.id.as_bytes());
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    let offset = i64::try_from(u64::from_le_bytes(bytes) % SPAWN_TIME_RANGE_SECS)
        .expect("bounded spawn_time offset fits i64");
    Ok(BASE_SPAWN_TIME.saturating_add(offset))
}

fn object_row_key(object: &EditorObject) -> Vec<u8> {
    format!(
        "{}{}:{}",
        String::from_utf8_lossy(OBJECT_ROW_PREFIX),
        object.kind,
        object.id
    )
    .into_bytes()
}

fn ledger_row_key(ledger_id: &str) -> Vec<u8> {
    format!(
        "{}{}",
        String::from_utf8_lossy(LEDGER_ROW_PREFIX),
        ledger_id
    )
    .into_bytes()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
