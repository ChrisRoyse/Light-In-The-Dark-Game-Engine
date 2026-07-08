use std::collections::BTreeMap;

use calyx_aster::vault::AsterVault;
use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Clock, Constellation, CxFlags, Input, LedgerRef,
    Modality, Panel, Result, Slot, SlotState, SlotVector, StructuredRecord, StructuredValue,
    structured_input_ref, structured_metadata,
};
use calyx_ledger::{ActorId, PayloadBuilder, RedactionPolicy, SubjectId};
use serde::Serialize;
use serde_json::json;

use crate::structured_anchor::extract_structured_anchors;
use crate::{IngestMicrobatchController, IngestPanelReadout, Registry};

pub const STRUCTURED_INGEST_ACTOR: &str = "calyx-registry-structured-ingest";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StructuredIngestCommit {
    pub ids: Vec<calyx_core::CxId>,
    pub readout: IngestPanelReadout,
    pub input_count: usize,
    pub panel_version: u32,
    pub measured_slot_count: usize,
    pub ledger_ref: Option<LedgerRef>,
    pub ledger_payload_blake3: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StructuredMeasureReadout {
    pub constellations: Vec<Constellation>,
    pub readout: IngestPanelReadout,
    pub input_count: usize,
    pub panel_version: u32,
    pub measured_slot_count: usize,
}

pub fn ingest_structured_records<C>(
    vault: &AsterVault<C>,
    panel: &Panel,
    registry: &Registry,
    records: &[StructuredRecord],
    admission: &IngestMicrobatchController,
    now_ms: u64,
) -> Result<StructuredIngestCommit>
where
    C: Clock,
{
    let measured = measure_structured_records(vault, panel, registry, records, admission, now_ms)?;
    let payload = ledger_payload(panel, records, &measured.constellations)?;
    let batch_commit = vault.put_batch_with_ingest_ledger_commit(
        measured.constellations,
        SubjectId::Query(blake3::hash(b"structured-ingest").as_bytes().to_vec()),
        payload.clone(),
        ActorId::Service(STRUCTURED_INGEST_ACTOR.to_string()),
    )?;
    Ok(StructuredIngestCommit {
        ids: batch_commit.ids,
        readout: measured.readout,
        input_count: measured.input_count,
        panel_version: measured.panel_version,
        measured_slot_count: measured.measured_slot_count,
        ledger_ref: batch_commit.ledger_ref,
        ledger_payload_blake3: blake3::hash(&payload).to_hex().to_string(),
    })
}

pub fn measure_structured_records<C>(
    vault: &AsterVault<C>,
    panel: &Panel,
    registry: &Registry,
    records: &[StructuredRecord],
    admission: &IngestMicrobatchController,
    now_ms: u64,
) -> Result<StructuredMeasureReadout>
where
    C: Clock,
{
    if records.is_empty() {
        return Err(structured_ingest_error(
            "structured ingest requires at least one record",
        ));
    }
    if panel.version == 0 {
        return Err(structured_ingest_error(
            "structured ingest panel version must be greater than zero",
        ));
    }
    let inputs = records
        .iter()
        .map(StructuredRecord::to_input)
        .collect::<Result<Vec<_>>>()?;
    let active_slots = active_structured_ingest_slots(panel)?;
    let mut outcomes = Vec::with_capacity(active_slots.len());
    for slot in &active_slots {
        let slot_inputs = slot.inputs(records, &inputs)?;
        let outcome =
            admission.measure_lens_batch(slot.slot.lens_id, &slot_inputs, now_ms, |batch| {
                registry.measure_batch(slot.slot.lens_id, batch)
            })?;
        outcomes.push(outcome);
    }
    let readout = admission.panel_readout(inputs.len(), outcomes);
    ensure_measured_readout(&readout, inputs.len())?;

    let mut constellations = Vec::with_capacity(inputs.len());
    for (index, (record, input)) in records.iter().zip(inputs.iter()).enumerate() {
        let mut slots = BTreeMap::new();
        for (slot_index, slot) in active_slots.iter().enumerate() {
            let outcome = &readout.outcomes[slot_index];
            let vector = outcome.vectors[index].clone();
            if vector.is_absent() {
                return Err(CalyxError::lens_unreachable(format!(
                    "structured ingest slot {} produced absent vector",
                    slot.slot.slot_key.key()
                )));
            }
            slots.insert(slot.slot.slot_id, vector);
        }
        let cx_id = vault.cx_id_for_input(&input.bytes, panel.version);
        let mut metadata = structured_metadata(input)?;
        metadata.insert(
            "structured.entity_type".to_string(),
            record.entity_type.clone(),
        );
        metadata.insert(
            "structured.ingest_actor".to_string(),
            STRUCTURED_INGEST_ACTOR.to_string(),
        );
        metadata.insert("structured.ingest_issue".to_string(), "1354".to_string());
        metadata.insert(
            "structured.panel_version".to_string(),
            panel.version.to_string(),
        );
        let anchor_extraction = extract_structured_anchors(record)?;
        metadata.insert(
            "structured.anchor_count".to_string(),
            anchor_extraction.anchors.len().to_string(),
        );
        if !anchor_extraction.anchors.is_empty() {
            metadata.insert(
                "structured.anchor_kinds".to_string(),
                anchor_extraction
                    .anchors
                    .iter()
                    .map(|anchor| anchor.kind.grounding_key())
                    .collect::<Vec<_>>()
                    .join(","),
            );
            metadata.insert(
                "structured.anchor_groups".to_string(),
                anchor_extraction.groups.join(","),
            );
        }
        constellations.push(Constellation {
            cx_id,
            vault_id: vault.vault_id(),
            panel_version: panel.version,
            created_at: now_ms.saturating_add(index as u64),
            input_ref: structured_input_ref(input)?,
            modality: Modality::Structured,
            slots,
            scalars: BTreeMap::from([
                (
                    "structured_input_bytes".to_string(),
                    input.bytes.len() as f64,
                ),
                (
                    "structured_record_fields".to_string(),
                    record.fields.len() as f64,
                ),
                (
                    "structured_measured_slots".to_string(),
                    active_slots.len() as f64,
                ),
            ]),
            metadata,
            flags: CxFlags {
                ungrounded: anchor_extraction.anchors.is_empty(),
                degraded: false,
                novel_region: false,
                redacted_input: false,
            },
            anchors: anchor_extraction.anchors,
            provenance: LedgerRef {
                seq: vault.latest_seq().saturating_add(1),
                hash: [0; 32],
            },
        });
    }

    Ok(StructuredMeasureReadout {
        constellations,
        readout,
        input_count: records.len(),
        panel_version: panel.version,
        measured_slot_count: active_slots.len(),
    })
}

#[derive(Clone, Debug)]
pub(crate) struct StructuredIngestSlot<'a> {
    pub(crate) slot: &'a Slot,
    pub(crate) source: StructuredSlotInputSource,
}

impl StructuredIngestSlot<'_> {
    fn inputs(
        &self,
        records: &[StructuredRecord],
        structured_inputs: &[Input],
    ) -> Result<Vec<Input>> {
        match &self.source {
            StructuredSlotInputSource::StructuredRecord => Ok(structured_inputs.to_vec()),
            StructuredSlotInputSource::TextField { field } => text_field_inputs(field, records),
            StructuredSlotInputSource::TemporalTimestampField { field, lens } => {
                timestamp_field_inputs(field, *lens, records)
            }
            StructuredSlotInputSource::TemporalPositionField { field } => {
                temporal_position_inputs(field, records)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StructuredSlotInputSource {
    StructuredRecord,
    TextField {
        field: String,
    },
    TemporalTimestampField {
        field: String,
        lens: TemporalTimestampLens,
    },
    TemporalPositionField {
        field: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TemporalTimestampLens {
    Recency,
    Periodic,
}

pub(crate) fn active_structured_ingest_slots(
    panel: &Panel,
) -> Result<Vec<StructuredIngestSlot<'_>>> {
    let mut slots = Vec::new();
    for slot in &panel.slots {
        if slot.state != SlotState::Active {
            continue;
        }
        if let Some(source) = temporal_input_source_from_slot(slot)? {
            slots.push(StructuredIngestSlot { slot, source });
            continue;
        }
        let source = match slot.modality {
            Modality::Structured => StructuredSlotInputSource::StructuredRecord,
            Modality::Text => StructuredSlotInputSource::TextField {
                field: text_field_name_from_slot_key(slot.slot_key.key())?,
            },
            other => {
                return Err(CalyxError::lens_unreachable(format!(
                    "structured ingest panel slot {} has unsupported modality {:?}",
                    slot.slot_key.key(),
                    other
                )));
            }
        };
        slots.push(StructuredIngestSlot { slot, source });
    }
    if slots.is_empty() {
        return Err(CalyxError::lens_unreachable(
            "structured ingest panel has no active structured/text slots",
        ));
    }
    Ok(slots)
}

fn temporal_input_source_from_slot(slot: &Slot) -> Result<Option<StructuredSlotInputSource>> {
    let key = slot.slot_key.key();
    let Some((field, kind)) = temporal_slot_field_and_kind(key)? else {
        return Ok(None);
    };
    if !(slot.retrieval_only && slot.excluded_from_dedup) {
        return Err(CalyxError::lens_frozen_violation(format!(
            "structured temporal slot {key} violates AP-60; temporal slots must be retrieval_only and excluded_from_dedup"
        )));
    }
    if slot.modality != Modality::Structured {
        return Err(CalyxError::lens_dim_mismatch(format!(
            "structured temporal slot {key} must use Structured modality"
        )));
    }
    Ok(Some(match kind {
        "temporal_recency" => StructuredSlotInputSource::TemporalTimestampField {
            field,
            lens: TemporalTimestampLens::Recency,
        },
        "temporal_periodic" => StructuredSlotInputSource::TemporalTimestampField {
            field,
            lens: TemporalTimestampLens::Periodic,
        },
        "temporal_position" => StructuredSlotInputSource::TemporalPositionField { field },
        _ => unreachable!("temporal_slot_field_and_kind returns only known temporal kinds"),
    }))
}

fn temporal_slot_field_and_kind(slot_key: &str) -> Result<Option<(String, &'static str)>> {
    let parts = slot_key.split('.').collect::<Vec<_>>();
    let Some(kind) = parts.last().copied() else {
        return Ok(None);
    };
    let kind = match kind {
        "temporal_recency" => "temporal_recency",
        "temporal_periodic" => "temporal_periodic",
        "temporal_position" => "temporal_position",
        _ => return Ok(None),
    };
    if parts.len() < 2 {
        return Err(CalyxError::lens_unreachable(format!(
            "structured temporal slot {slot_key} must end with .<field>.{kind}"
        )));
    }
    let field = parts[parts.len() - 2];
    if field.trim().is_empty() {
        return Err(CalyxError::lens_unreachable(format!(
            "structured temporal slot {slot_key} has empty source field"
        )));
    }
    Ok(Some((field.to_string(), kind)))
}

fn text_field_name_from_slot_key(slot_key: &str) -> Result<String> {
    let parts = slot_key.split('.').collect::<Vec<_>>();
    if parts.len() < 2 || parts.last().copied() != Some("text_embedding") {
        return Err(CalyxError::lens_unreachable(format!(
            "structured ingest text slot {slot_key} must end with .<field>.text_embedding"
        )));
    }
    let field = parts[parts.len() - 2];
    if field.trim().is_empty() {
        return Err(CalyxError::lens_unreachable(format!(
            "structured ingest text slot {slot_key} has empty source field"
        )));
    }
    Ok(field.to_string())
}

fn text_field_inputs(field: &str, records: &[StructuredRecord]) -> Result<Vec<Input>> {
    let mut inputs = Vec::with_capacity(records.len());
    for (index, record) in records.iter().enumerate() {
        let Some(value) = record.fields.get(field) else {
            return Err(CalyxError::lens_unreachable(format!(
                "structured ingest text field {field} missing on record {index} entity {}",
                record.entity_type
            )));
        };
        let StructuredValue::Text(text) = value else {
            return Err(CalyxError::lens_unreachable(format!(
                "structured ingest text field {field} on record {index} entity {} has non-text value",
                record.entity_type
            )));
        };
        if text.trim().is_empty() {
            return Err(CalyxError::lens_unreachable(format!(
                "structured ingest text field {field} on record {index} entity {} is empty",
                record.entity_type
            )));
        }
        inputs.push(
            Input::new(Modality::Text, text.as_bytes().to_vec())
                .with_pointer(format!("structured://{}/{field}", record.entity_type)),
        );
    }
    Ok(inputs)
}

fn timestamp_field_inputs(
    field: &str,
    lens: TemporalTimestampLens,
    records: &[StructuredRecord],
) -> Result<Vec<Input>> {
    let mut inputs = Vec::with_capacity(records.len());
    for (index, record) in records.iter().enumerate() {
        let timestamp = temporal_timestamp_value(field, record, index)?;
        inputs.push(
            Input::new(Modality::Structured, timestamp.to_le_bytes().to_vec()).with_pointer(
                format!(
                    "structured://{}/{field}/{}",
                    record.entity_type,
                    match lens {
                        TemporalTimestampLens::Recency => "temporal_recency",
                        TemporalTimestampLens::Periodic => "temporal_periodic",
                    }
                ),
            ),
        );
    }
    Ok(inputs)
}

fn temporal_position_inputs(field: &str, records: &[StructuredRecord]) -> Result<Vec<Input>> {
    let mut timestamps = Vec::with_capacity(records.len());
    for (index, record) in records.iter().enumerate() {
        timestamps.push((temporal_timestamp_value(field, record, index)?, index));
    }
    timestamps.sort_by_key(|(timestamp, index)| (*timestamp, *index));
    let mut ranks = vec![0_u64; records.len()];
    for (rank, (_, index)) in timestamps.into_iter().enumerate() {
        ranks[index] = rank as u64;
    }
    let total = if records.len() > 1 {
        (records.len() - 1) as u64
    } else {
        1
    };
    let mut inputs = Vec::with_capacity(records.len());
    for (index, record) in records.iter().enumerate() {
        let mut bytes = Vec::with_capacity(16);
        bytes.extend_from_slice(&ranks[index].to_le_bytes());
        bytes.extend_from_slice(&total.to_le_bytes());
        inputs.push(
            Input::new(Modality::Structured, bytes).with_pointer(format!(
                "structured://{}/{field}/temporal_position",
                record.entity_type
            )),
        );
    }
    Ok(inputs)
}

fn temporal_timestamp_value(field: &str, record: &StructuredRecord, index: usize) -> Result<i64> {
    let Some(value) = record.fields.get(field) else {
        return Err(temporal_field_error(format!(
            "structured temporal field {field} missing on record {index} entity {}",
            record.entity_type
        )));
    };
    match value {
        StructuredValue::I64(value) => Ok(*value),
        StructuredValue::U64(value) => i64::try_from(*value).map_err(|_| {
            temporal_field_error(format!(
                "structured temporal field {field} on record {index} entity {} exceeds i64 Unix seconds",
                record.entity_type
            ))
        }),
        StructuredValue::Text(value) => {
            if value.trim() != value || value.is_empty() {
                return Err(temporal_field_error(format!(
                    "structured temporal field {field} on record {index} entity {} must be an unpadded Unix-seconds integer",
                    record.entity_type
                )));
            }
            value.parse::<i64>().map_err(|error| {
                temporal_field_error(format!(
                    "structured temporal field {field} on record {index} entity {} is not a Unix-seconds integer: {error}",
                    record.entity_type
                ))
            })
        }
        _ => Err(temporal_field_error(format!(
            "structured temporal field {field} on record {index} entity {} must be i64, u64, or integer text Unix seconds",
            record.entity_type
        ))),
    }
}

fn ensure_measured_readout(readout: &IngestPanelReadout, input_len: usize) -> Result<()> {
    if readout.acknowledged_inputs != input_len {
        return Err(CalyxError::lens_dim_mismatch(format!(
            "structured ingest acknowledged {} inputs for {input_len}",
            readout.acknowledged_inputs
        )));
    }
    for outcome in &readout.outcomes {
        if outcome.status != crate::IngestLensOutcomeStatus::Measured {
            return Err(CalyxError::lens_unreachable(format!(
                "structured ingest lens {} was {:?}",
                outcome.lens_id, outcome.status
            )));
        }
        if outcome.vectors.len() != input_len {
            return Err(CalyxError::lens_dim_mismatch(format!(
                "structured ingest lens {} returned {} vectors for {input_len} inputs",
                outcome.lens_id,
                outcome.vectors.len()
            )));
        }
        if outcome.vectors.iter().any(SlotVector::is_absent) {
            return Err(CalyxError::lens_unreachable(format!(
                "structured ingest lens {} returned absent vectors",
                outcome.lens_id
            )));
        }
    }
    Ok(())
}

fn ledger_payload(
    panel: &Panel,
    records: &[StructuredRecord],
    constellations: &[Constellation],
) -> Result<Vec<u8>> {
    let mut payload = PayloadBuilder::default();
    payload
        .insert_str("mode", STRUCTURED_INGEST_ACTOR)
        .insert_u64("count", records.len() as u64)
        .insert_u64("panel_version", panel.version as u64)
        .insert_value(
            "entity_type",
            json!(
                records
                    .iter()
                    .map(|record| record.entity_type.as_str())
                    .collect::<Vec<_>>()
            ),
        )
        .insert_u64(
            "anchor_count",
            constellations
                .iter()
                .map(|cx| cx.anchors.len() as u64)
                .sum::<u64>(),
        )
        .insert_value(
            "anchor_kind",
            json!(
                constellations
                    .iter()
                    .flat_map(|cx| cx.anchors.iter())
                    .map(|anchor| anchor.kind.grounding_key())
                    .collect::<Vec<_>>()
            ),
        )
        .insert_value(
            "cx_id",
            json!(
                constellations
                    .iter()
                    .map(|cx| cx.cx_id.to_string())
                    .collect::<Vec<_>>()
            ),
        );
    Ok(RedactionPolicy::default().apply_to_payload(&payload))
}

fn structured_ingest_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "provide non-empty structured records and a versioned structured panel",
    }
}

fn temporal_field_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "provide a real Unix-seconds timestamp in the structured temporal source field",
    }
}
