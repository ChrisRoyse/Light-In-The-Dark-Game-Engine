//! Durable next-occurrence prediction rows over Aster recurrence series.

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::AsterVault;
use calyx_core::{Clock, CxId, Seq, content_address};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{OracleError, TimePrediction, predict_next_occurrence_with_tz_offset};

pub const TIME_PREDICTION_KEY_PREFIX: &[u8] = b"oracle-time-prediction/v1";
pub const TIME_PREDICTION_SCHEMA: &str = "calyx.oracle.time_prediction.v1";

const ACTOR: &str = "calyx-oracle-time-prediction";
const ISSUE: u64 = 1_409;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimePredictionRow {
    pub schema: String,
    pub issue: u64,
    pub cx_id: CxId,
    pub source_snapshot_seq: Seq,
    pub written_at_seq: Seq,
    pub confidence_ceiling: f32,
    pub tz_offset_secs: i32,
    pub prediction: TimePrediction,
    pub lowered_artifact: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimePredictionRun {
    pub key: Vec<u8>,
    pub source_snapshot_seq: Seq,
    pub write_seq: Seq,
    pub row: TimePredictionRow,
    pub value_digest_hex: String,
}

pub fn time_prediction_key(cx_id: CxId, confidence_ceiling: f32, tz_offset_secs: i32) -> Vec<u8> {
    let mut key = Vec::new();
    key.extend_from_slice(TIME_PREDICTION_KEY_PREFIX);
    key.extend_from_slice(cx_id.as_bytes());
    key.extend_from_slice(&confidence_ceiling.to_bits().to_be_bytes());
    key.extend_from_slice(&tz_offset_secs.to_be_bytes());
    key
}

pub fn materialize_time_prediction<C>(
    vault: &AsterVault<C>,
    cx_id: CxId,
    confidence_ceiling: f32,
    tz_offset_secs: i32,
    clock: &dyn Clock,
) -> Result<TimePredictionRun, OracleError>
where
    C: Clock,
{
    let source_snapshot_seq = vault.latest_seq();
    let prediction =
        predict_next_occurrence_with_tz_offset(vault, cx_id, confidence_ceiling, tz_offset_secs)
            .map_err(OracleError::from)?;
    let key = time_prediction_key(cx_id, confidence_ceiling, tz_offset_secs);
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    let row = TimePredictionRow {
        schema: TIME_PREDICTION_SCHEMA.to_string(),
        issue: ISSUE,
        cx_id,
        source_snapshot_seq,
        written_at_seq: predicted_write_seq,
        confidence_ceiling,
        tz_offset_secs,
        lowered_artifact: lowered_artifact(&prediction),
        prediction,
    };
    let value = serde_json::to_vec(&row).map_err(codec_error)?;
    let write_seq = vault
        .write_cf_batch_with_ledger_entry(
            [(ColumnFamily::Graph, key.clone(), value.clone())],
            EntryKind::Answer,
            SubjectId::Query(subject_hash(&key, &row)),
            ledger_payload(&row, clock)?,
            ActorId::Service(ACTOR.to_string()),
        )
        .map_err(|_| OracleError::LedgerWriteFailure)?;
    vault.flush().map_err(|_| OracleError::LedgerWriteFailure)?;
    let readback = read_time_prediction_at(vault, write_seq, &key)?.ok_or_else(|| {
        OracleError::ArtifactCodec {
            detail: "time prediction row was absent after write".to_string(),
        }
    })?;
    if readback != row {
        return Err(OracleError::ArtifactCodec {
            detail: "time prediction readback differed".to_string(),
        });
    }
    Ok(TimePredictionRun {
        key,
        source_snapshot_seq,
        write_seq,
        row,
        value_digest_hex: hex_bytes(&content_address([value.as_slice()])),
    })
}

pub fn read_time_prediction_at<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
) -> Result<Option<TimePredictionRow>, OracleError>
where
    C: Clock,
{
    let Some(bytes) = vault
        .read_cf_at(snapshot, ColumnFamily::Graph, key)
        .map_err(oracle_runtime)?
    else {
        return Ok(None);
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(codec_error)
}

fn lowered_artifact(prediction: &TimePrediction) -> Value {
    json!({
        "kind": "time_next_occurrence_prediction",
        "cx_id": prediction.cx_id,
        "t_hat": prediction.t_hat,
        "interval": prediction.interval,
        "confidence": prediction.confidence,
        "support": prediction.support,
        "active_support": prediction.active_support,
        "rolled_support": prediction.rolled_support,
        "cadence_secs": prediction.cadence_secs,
    })
}

fn ledger_payload(row: &TimePredictionRow, clock: &dyn Clock) -> Result<Vec<u8>, OracleError> {
    let value = serde_json::to_vec(&json!({
        "mode": "time_prediction",
        "cx_id": row.cx_id,
        "t_hat": row.prediction.t_hat,
        "confidence": row.prediction.confidence,
        "support": row.prediction.support,
        "source_snapshot_seq": row.source_snapshot_seq,
        "written_at_seq": row.written_at_seq,
        "ts": clock.now(),
    }))
    .map_err(codec_error)?;
    RedactionPolicy::check_payload(&value).map_err(|_| OracleError::LedgerWriteFailure)?;
    Ok(value)
}

fn subject_hash(key: &[u8], row: &TimePredictionRow) -> Vec<u8> {
    content_address([
        key,
        row.cx_id.as_bytes(),
        &row.prediction.t_hat.0.to_be_bytes(),
        &row.tz_offset_secs.to_be_bytes(),
    ])
    .to_vec()
}

fn oracle_runtime(error: calyx_core::CalyxError) -> OracleError {
    OracleError::ArtifactCodec {
        detail: format!("{}: {}", error.code, error.message),
    }
}

fn codec_error(error: serde_json::Error) -> OracleError {
    OracleError::ArtifactCodec {
        detail: format!("time prediction JSON codec: {error}"),
    }
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
