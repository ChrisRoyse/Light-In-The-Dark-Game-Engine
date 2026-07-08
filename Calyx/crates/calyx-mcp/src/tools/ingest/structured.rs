use calyx_core::{CalyxError, StructuredRecord};
use calyx_registry::{
    IngestMicrobatchController, ingest_structured_records, load_vault_panel_state,
    measure_structured_records,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::protocol::ToolDef;
use crate::schema::{array_schema, object_schema, string_schema};
use crate::server::{McpServer, Tool, ToolError, ToolResult};

use super::report::constellation_report;
use super::{decode, open_vault, resolve_requested_vault};

pub(super) fn register(server: &mut McpServer) -> Result<(), CalyxError> {
    server.register(Box::new(IngestStructuredTool))?;
    server.register(Box::new(MeasureStructuredTool))?;
    Ok(())
}

struct IngestStructuredTool;
struct MeasureStructuredTool;

impl Tool for IngestStructuredTool {
    fn def(&self) -> ToolDef {
        def(
            "calyx.ingest_structured",
            "ingest structured records into a Calyx vault",
            "store typed structured records through the active structured panel",
            object_schema(&[
                ("vault", string_schema(), true),
                ("record", structured_record_schema(), false),
                ("batch", array_schema(structured_record_schema()), false),
            ]),
        )
    }

    fn call(&self, params: Value) -> ToolResult<Value> {
        let args: StructuredBatchArgs = decode("calyx.ingest_structured", params)?;
        let records = records_arg(args.record, args.batch)?;
        let resolved = resolve_requested_vault(&args.vault)?;
        let vault = open_vault(&resolved)?;
        let state = load_vault_panel_state(&resolved.path)?;
        let commit = ingest_structured_records(
            &vault,
            &state.panel,
            &state.registry,
            &records,
            &IngestMicrobatchController::default(),
            crate::tools::vault::now_ms(),
        )?;
        vault.flush()?;
        Ok(json!({
            "status": "ingested_structured",
            "cx_ids": commit.ids.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "input_count": commit.input_count,
            "panel_version": commit.panel_version,
            "measured_slot_count": commit.measured_slot_count,
            "ledger_ref": commit.ledger_ref,
            "ledger_payload_blake3": commit.ledger_payload_blake3,
            "readout": commit.readout,
        }))
    }

    fn requires_authn(&self) -> bool {
        true
    }
}

impl Tool for MeasureStructuredTool {
    fn def(&self) -> ToolDef {
        def(
            "calyx.measure_structured",
            "measure a structured record without storing it",
            "preview typed structured-record slots before durable ingest",
            object_schema(&[
                ("vault", string_schema(), true),
                ("record", structured_record_schema(), true),
            ]),
        )
    }

    fn call(&self, params: Value) -> ToolResult<Value> {
        let args: StructuredRecordArgs = decode("calyx.measure_structured", params)?;
        let resolved = resolve_requested_vault(&args.vault)?;
        let vault = open_vault(&resolved)?;
        let state = load_vault_panel_state(&resolved.path)?;
        let measured = measure_structured_records(
            &vault,
            &state.panel,
            &state.registry,
            &[args.record],
            &IngestMicrobatchController::default(),
            crate::tools::vault::now_ms(),
        )?;
        let constellation = measured
            .constellations
            .first()
            .ok_or_else(|| ToolError::invalid_params("structured measure produced no record"))?;
        Ok(json!({
            "status": "measured_structured",
            "input_count": measured.input_count,
            "panel_version": measured.panel_version,
            "measured_slot_count": measured.measured_slot_count,
            "readout": measured.readout,
            "constellation": constellation_report(constellation, &state),
        }))
    }

    fn requires_authn(&self) -> bool {
        false
    }
}

#[derive(Deserialize)]
struct StructuredBatchArgs {
    vault: String,
    record: Option<StructuredRecord>,
    batch: Option<Vec<StructuredRecord>>,
}

#[derive(Deserialize)]
struct StructuredRecordArgs {
    vault: String,
    record: StructuredRecord,
}

fn records_arg(
    record: Option<StructuredRecord>,
    batch: Option<Vec<StructuredRecord>>,
) -> ToolResult<Vec<StructuredRecord>> {
    match (record, batch) {
        (Some(_), Some(_)) => Err(ToolError::invalid_params(
            "record and batch are mutually exclusive",
        )),
        (Some(record), None) => Ok(vec![record]),
        (None, Some(batch)) if batch.is_empty() => {
            Err(ToolError::invalid_params("batch must not be empty"))
        }
        (None, Some(batch)) => Ok(batch),
        (None, None) => Err(ToolError::invalid_params(
            "calyx.ingest_structured requires record or batch",
        )),
    }
}

fn structured_record_schema() -> Value {
    json!({
        "type": "object",
        "required": ["entity_type", "fields"],
        "properties": {
            "entity_type": string_schema(),
            "fields": {
                "type": "object",
                "additionalProperties": {
                    "oneOf": [
                        { "type": "object", "required": ["null"] },
                        { "type": "object", "required": ["bool"] },
                        { "type": "object", "required": ["i64"] },
                        { "type": "object", "required": ["u64"] },
                        { "type": "object", "required": ["f64"] },
                        { "type": "object", "required": ["text"] },
                        { "type": "object", "required": ["bytes"] }
                    ]
                }
            }
        }
    })
}

fn def(name: &str, description: &str, use_when: &str, input_schema: Value) -> ToolDef {
    ToolDef {
        name: name.to_string(),
        description: description.to_string(),
        use_when: use_when.to_string(),
        input_schema,
    }
}
