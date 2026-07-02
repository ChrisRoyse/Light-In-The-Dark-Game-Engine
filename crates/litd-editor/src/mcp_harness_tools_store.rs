use std::{fs, path::Path};

use calyx_aster::{cf::ColumnFamily, plain_column::PlainColumn, vault::AsterVault};
use calyx_core::{SystemClock, VaultId};
use litd_engine::EngineError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::history::stable_fingerprint;

use super::{
    HarnessAssertionVerdict, HarnessBotDriveRecord, HarnessCalyxSignalsRecord, HarnessEventRecord,
    HarnessOracleRunRecord, HarnessPevRunRecord, HarnessPevTranscriptRecord,
    HarnessPevTranscriptTurn, HarnessRunRecord, HarnessScreenshotDiffRecord,
    HarnessSnapshotBranchRecord,
    mcp_harness_tools_bot_validation::validate_bot_drive_record,
    mcp_harness_tools_calyx_signals::validate_calyx_signals_record,
    mcp_harness_tools_feedback::validate_feedback_stream,
    mcp_harness_tools_oracles::validate_oracle_run_record,
    mcp_harness_tools_run_support::validate_run_record,
    mcp_harness_tools_sandbox::{HarnessSandboxBatchRecord, validate_sandbox_batch_record},
    mcp_harness_tools_visual::validate_screenshot_diff_record,
};

pub const MCP_HARNESS_STATE_SCHEMA: &str = "litd.mcp.agent_harness.state.v9";
pub const MCP_HARNESS_LEDGER_SCHEMA: &str = "litd.mcp.agent_harness.ledger.v9";

const HARNESS_ASTER_COLLECTION: &str = "litd_agent_harness";
const HARNESS_LEDGER_COLUMN: &[u8] = b"agent_harness_ledger_json";
const HARNESS_ROW_PREFIX: &str = "agent_harness/ledger/";
const HARNESS_VAULT_ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FC1";
const HARNESS_VAULT_PURPOSE: &[u8] = b"litd-agent-harness-issue1178";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpHarnessState {
    pub schema: String,
    pub issue: u32,
    pub state_id: String,
    pub source_of_truth: String,
    pub update_count: u64,
    pub runs: Vec<HarnessRunRecord>,
    #[serde(default)]
    pub sandbox_batches: Vec<HarnessSandboxBatchRecord>,
    pub snapshots: Vec<HarnessSnapshotBranchRecord>,
    pub assertions: Vec<HarnessAssertionVerdict>,
    pub oracle_runs: Vec<HarnessOracleRunRecord>,
    pub bot_runs: Vec<HarnessBotDriveRecord>,
    pub screenshot_diffs: Vec<HarnessScreenshotDiffRecord>,
    pub calyx_signals: Vec<HarnessCalyxSignalsRecord>,
    pub pev_runs: Vec<HarnessPevRunRecord>,
    pub pev_transcripts: Vec<HarnessPevTranscriptRecord>,
    pub events: Vec<HarnessEventRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpHarnessStateReadback {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub state_fingerprint: String,
    pub state: McpHarnessState,
    pub run_count: usize,
    pub assertion_count: usize,
    pub oracle_run_count: usize,
    pub pev_transcript_count: usize,
    pub event_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpHarnessLedger {
    pub schema: String,
    pub issue: u32,
    pub ledger_id: String,
    pub source_of_truth: String,
    pub record_count: usize,
    pub records: Vec<McpHarnessLedgerRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpHarnessLedgerRecord {
    pub event: HarnessEventRecord,
    pub state_path: String,
    pub state_sha256: String,
    pub state_bytes: u64,
    pub state_fingerprint: String,
    #[serde(default)]
    pub transcript_turns: Vec<HarnessPevTranscriptTurn>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpHarnessLedgerReadback {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub ledger: McpHarnessLedger,
    pub aster: HarnessAsterReadback,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessAsterReadback {
    pub seq: u64,
    pub graph_rows: usize,
    pub cell_key: String,
    pub index_key: String,
    pub sha256: String,
    pub bytes: u64,
}

impl McpHarnessState {
    pub fn new(state_id: impl Into<String>) -> Result<Self, EngineError> {
        let state = Self {
            schema: MCP_HARNESS_STATE_SCHEMA.to_string(),
            issue: 1178,
            state_id: state_id.into(),
            source_of_truth: "MCP agent harness state JSON + Aster ledger rows".to_string(),
            update_count: 0,
            runs: Vec::new(),
            sandbox_batches: Vec::new(),
            snapshots: Vec::new(),
            assertions: Vec::new(),
            oracle_runs: Vec::new(),
            bot_runs: Vec::new(),
            screenshot_diffs: Vec::new(),
            calyx_signals: Vec::new(),
            pev_runs: Vec::new(),
            pev_transcripts: Vec::new(),
            events: Vec::new(),
        };
        validate_mcp_harness_state(&state)?;
        Ok(state)
    }
}

pub fn load_or_create_mcp_harness_state(
    path: impl AsRef<Path>,
    state_id: impl Into<String>,
) -> Result<McpHarnessState, EngineError> {
    let path = path.as_ref();
    validate_path("state_path", path)?;
    let state_id = state_id.into();
    if path.exists() {
        let state = read_mcp_harness_state(path)?.state;
        if state.state_id != state_id {
            return Err(store_error("state_id", "state_id mismatch"));
        }
        Ok(state)
    } else {
        McpHarnessState::new(state_id)
    }
}

pub fn write_mcp_harness_state(
    path: impl AsRef<Path>,
    state: &McpHarnessState,
) -> Result<McpHarnessStateReadback, EngineError> {
    validate_mcp_harness_state(state)?;
    let path = path.as_ref();
    validate_path("state_path", path)?;
    let bytes = serialize(state, "mcp-harness-state-json")?;
    write_state_file(path, &bytes)?;
    let readback = read_mcp_harness_state(path)?;
    if readback.state != *state {
        return Err(store_error("state.readback", "state readback mismatch"));
    }
    Ok(readback)
}

pub fn read_mcp_harness_state(
    path: impl AsRef<Path>,
) -> Result<McpHarnessStateReadback, EngineError> {
    let path = path.as_ref();
    validate_path("state_path", path)?;
    let bytes = fs::read(path).map_err(|error| store_error("state.read", error))?;
    let state: McpHarnessState =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-harness-state-json",
            reason: format!("parse harness state {}: {error}", path.display()),
        })?;
    readback_from_state(path, bytes.len() as u64, sha256_hex(&bytes), state)
}

pub fn write_mcp_harness_ledger(
    path: impl AsRef<Path>,
    aster_dir: impl AsRef<Path>,
    ledger_id: impl Into<String>,
    event: HarnessEventRecord,
    state_readback: &McpHarnessStateReadback,
    transcript_turns: Vec<HarnessPevTranscriptTurn>,
) -> Result<McpHarnessLedgerReadback, EngineError> {
    let ledger = McpHarnessLedger {
        schema: MCP_HARNESS_LEDGER_SCHEMA.to_string(),
        issue: 1178,
        ledger_id: ledger_id.into(),
        source_of_truth: "Aster agent harness ledger row + ledger JSON file".to_string(),
        record_count: 1,
        records: vec![McpHarnessLedgerRecord {
            event,
            state_path: state_readback.path.clone(),
            state_sha256: state_readback.sha256.clone(),
            state_bytes: state_readback.bytes,
            state_fingerprint: state_readback.state_fingerprint.clone(),
            transcript_turns,
        }],
    };
    validate_mcp_harness_ledger(&ledger)?;
    let bytes = serialize(&ledger, "mcp-harness-ledger-json")?;
    let aster = write_aster_ledger(aster_dir.as_ref(), &ledger.ledger_id, &bytes)?;
    let path = path.as_ref();
    validate_path("ledger_path", path)?;
    write_state_file(path, &bytes)?;
    let readback = read_mcp_harness_ledger(path)?;
    if readback.ledger != ledger {
        return Err(store_error("ledger.readback", "ledger readback mismatch"));
    }
    Ok(McpHarnessLedgerReadback { aster, ..readback })
}

pub fn read_mcp_harness_ledger(
    path: impl AsRef<Path>,
) -> Result<McpHarnessLedgerReadback, EngineError> {
    let path = path.as_ref();
    validate_path("ledger_path", path)?;
    let bytes = fs::read(path).map_err(|error| store_error("ledger.read", error))?;
    let ledger: McpHarnessLedger =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-harness-ledger-json",
            reason: format!("parse harness ledger {}: {error}", path.display()),
        })?;
    validate_mcp_harness_ledger(&ledger)?;
    Ok(McpHarnessLedgerReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        ledger,
        aster: HarnessAsterReadback {
            seq: 0,
            graph_rows: 0,
            cell_key: "file-readback".to_string(),
            index_key: "file-readback".to_string(),
            sha256: sha256_hex(&bytes),
            bytes: bytes.len() as u64,
        },
    })
}

pub fn read_mcp_harness_aster_ledger(
    aster_dir: impl AsRef<Path>,
    ledger_id: &str,
) -> Result<Option<HarnessAsterReadback>, EngineError> {
    validate_token("ledger_id", ledger_id)?;
    let aster_dir = aster_dir.as_ref();
    if !aster_dir.exists() {
        return Ok(None);
    }
    let vault = open_aster(aster_dir)?;
    let column = PlainColumn::new(&vault, HARNESS_ASTER_COLLECTION)
        .map_err(|error| store_error("aster.column", error))?;
    let seq = vault.latest_seq();
    let row = ledger_row(ledger_id);
    let Some(bytes) = column
        .get(seq, &row, HARNESS_LEDGER_COLUMN)
        .map_err(|error| store_error("aster.get", error))?
    else {
        return Ok(None);
    };
    let raw = vault
        .scan_cf_at(seq, ColumnFamily::Graph)
        .map_err(|error| store_error("aster.graph_scan", error))?;
    Ok(Some(HarnessAsterReadback {
        seq,
        graph_rows: raw.len(),
        cell_key: "loaded".to_string(),
        index_key: "loaded".to_string(),
        sha256: sha256_hex(&bytes),
        bytes: bytes.len() as u64,
    }))
}

pub fn validate_mcp_harness_state(state: &McpHarnessState) -> Result<(), EngineError> {
    if state.schema != MCP_HARNESS_STATE_SCHEMA
        || state.issue != 1178
        || state.state_id.trim().is_empty()
        || state.source_of_truth.trim().is_empty()
        || state.events.len() != state.update_count as usize
    {
        return Err(store_error(
            "state",
            "schema, issue, identity, or event count is invalid",
        ));
    }
    for signal in &state.calyx_signals {
        validate_calyx_signals_record(signal)?;
    }
    for run in &state.runs {
        validate_run_record(run)?;
    }
    for batch in &state.sandbox_batches {
        validate_sandbox_batch_record(batch)?;
    }
    for assertion in &state.assertions {
        validate_assertion_verdict(assertion)?;
    }
    for oracle in &state.oracle_runs {
        validate_oracle_run_record(oracle)?;
    }
    for bot_run in &state.bot_runs {
        validate_bot_drive_record(bot_run)?;
    }
    for diff in &state.screenshot_diffs {
        validate_screenshot_diff_record(diff)?;
    }
    for event in &state.events {
        validate_feedback_stream(&event.feedback)?;
    }
    Ok(())
}

fn validate_assertion_verdict(verdict: &HarnessAssertionVerdict) -> Result<(), EngineError> {
    if verdict.verdict_id.trim().is_empty()
        || verdict.run_id.trim().is_empty()
        || verdict.check_count != verdict.checks.len()
        || verdict.passed_count + verdict.failed_count != verdict.check_count
    {
        return Err(store_error(
            "assertions",
            "assertion verdict identity or counts are invalid",
        ));
    }
    let expected = if verdict.failed_count == 0 {
        "passed"
    } else {
        "failed"
    };
    if verdict.verdict != expected {
        return Err(store_error(
            "assertions",
            "assertion verdict status is invalid",
        ));
    }
    for check in &verdict.checks {
        if check.assertion_id.trim().is_empty()
            || check.expected.trim().is_empty()
            || check.actual.trim().is_empty()
            || check.reason.trim().is_empty()
        {
            return Err(store_error(
                "assertions.check",
                "assertion check details are invalid",
            ));
        }
    }
    Ok(())
}

pub fn validate_mcp_harness_ledger(ledger: &McpHarnessLedger) -> Result<(), EngineError> {
    if ledger.schema != MCP_HARNESS_LEDGER_SCHEMA
        || ledger.issue != 1178
        || ledger.ledger_id.trim().is_empty()
        || ledger.record_count != ledger.records.len()
        || ledger.records.is_empty()
    {
        return Err(store_error(
            "ledger",
            "schema, issue, and count are invalid",
        ));
    }
    for record in &ledger.records {
        if record.state_sha256.len() != 64
            || record.state_bytes == 0
            || record.state_fingerprint.trim().is_empty()
            || record.event.affected_ids.is_empty()
        {
            return Err(store_error("record", "required record fields are invalid"));
        }
        validate_feedback_stream(&record.event.feedback)?;
    }
    Ok(())
}

fn write_aster_ledger(
    dir: &Path,
    ledger_id: &str,
    bytes: &[u8],
) -> Result<HarnessAsterReadback, EngineError> {
    let vault = open_aster(dir)?;
    let column = PlainColumn::new(&vault, HARNESS_ASTER_COLLECTION)
        .map_err(|error| store_error("aster.column", error))?;
    let row = ledger_row(ledger_id);
    let commit = column
        .put(&row, HARNESS_LEDGER_COLUMN, bytes)
        .map_err(|error| store_error("aster.put", error))?;
    let value = column
        .get(commit.seq, &row, HARNESS_LEDGER_COLUMN)
        .map_err(|error| store_error("aster.get", error))?
        .ok_or_else(|| store_error("aster.get", "ledger missing immediately after put"))?;
    if value != bytes {
        return Err(store_error(
            "aster.readback",
            "ledger bytes differed after put",
        ));
    }
    let raw = vault
        .scan_cf_at(commit.seq, ColumnFamily::Graph)
        .map_err(|error| store_error("aster.graph_scan", error))?;
    let cell_ok = raw
        .iter()
        .any(|(key, value)| key == &commit.cell_key && value.as_slice() == bytes);
    let index_ok = raw
        .iter()
        .any(|(key, value)| key == &commit.index_key && value.as_slice() == bytes);
    if !cell_ok || !index_ok {
        return Err(store_error(
            "aster.graph_cf",
            "Aster Graph CF did not contain both harness ledger rows",
        ));
    }
    Ok(HarnessAsterReadback {
        seq: commit.seq,
        graph_rows: raw.len(),
        cell_key: hex_preview(&commit.cell_key),
        index_key: hex_preview(&commit.index_key),
        sha256: sha256_hex(bytes),
        bytes: bytes.len() as u64,
    })
}

fn readback_from_state(
    path: &Path,
    bytes: u64,
    sha256: String,
    state: McpHarnessState,
) -> Result<McpHarnessStateReadback, EngineError> {
    validate_mcp_harness_state(&state)?;
    Ok(McpHarnessStateReadback {
        path: path.display().to_string(),
        bytes,
        sha256,
        state_fingerprint: stable_fingerprint(&state)?,
        run_count: state.runs.len(),
        assertion_count: state.assertions.len(),
        oracle_run_count: state.oracle_runs.len(),
        pev_transcript_count: state.pev_transcripts.len(),
        event_count: state.events.len(),
        state,
    })
}

fn serialize<T: Serialize>(value: &T, format: &'static str) -> Result<Vec<u8>, EngineError> {
    serde_json::to_vec_pretty(value).map_err(|error| EngineError::SerializationFailed {
        format,
        reason: format!("serialize harness artifact: {error}"),
    })
}

fn write_state_file(path: &Path, bytes: &[u8]) -> Result<(), EngineError> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| store_error("state.parent", error))?;
    }
    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, bytes).map_err(|error| store_error("state.write_tmp", error))?;
    let tmp_bytes = fs::read(&tmp_path).map_err(|error| store_error("state.read_tmp", error))?;
    if tmp_bytes != bytes {
        return Err(store_error(
            "state.tmp_readback",
            "temp bytes did not match write",
        ));
    }
    if path.exists() {
        fs::remove_file(path).map_err(|error| store_error("state.replace", error))?;
    }
    fs::rename(&tmp_path, path).map_err(|error| store_error("state.rename", error))
}

fn open_aster(dir: &Path) -> Result<AsterVault<SystemClock>, EngineError> {
    let vault_id = HARNESS_VAULT_ID
        .parse::<VaultId>()
        .map_err(|error| store_error("aster.vault_id", error))?;
    AsterVault::open(
        dir,
        vault_id,
        HARNESS_VAULT_PURPOSE.to_vec(),
        Default::default(),
    )
    .map_err(|error| store_error("aster.open", error))
}

fn ledger_row(ledger_id: &str) -> Vec<u8> {
    format!("{HARNESS_ROW_PREFIX}{ledger_id}").into_bytes()
}

fn validate_path(field: &str, path: &Path) -> Result<(), EngineError> {
    if path.as_os_str().is_empty() {
        return Err(store_error(field, "path must be non-empty"));
    }
    Ok(())
}

fn validate_token(field: &str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty() || value.contains(['\n', '\r', '\t']) {
        return Err(store_error(
            field,
            "value must be non-empty and single-line",
        ));
    }
    Ok(())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn store_error(field: impl Into<String>, reason: impl ToString) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.mcp_harness_tools.store.{}", field.into()),
        reason: reason.to_string(),
    }
}

fn hex_preview(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take(18)
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join("")
}
