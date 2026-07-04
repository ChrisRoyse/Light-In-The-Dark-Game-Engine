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

use crate::{IngestMicrobatchController, IngestPanelReadout, Registry};

pub const STRUCTURED_INGEST_ACTOR: &str = "calyx-registry-structured-ingest";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StructuredIngestCommit {
    pub ids: Vec<calyx_core::CxId>,
    pub readout: IngestPanelReadout,
    pub input_count: usize,
    pub panel_version: u32,
    pub measured_slot_count: usize,
    pub ledger_payload_blake3: String,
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
            anchors: Vec::new(),
            provenance: LedgerRef {
                seq: vault.latest_seq().saturating_add(1),
                hash: [0; 32],
            },
            flags: CxFlags {
                ungrounded: true,
                degraded: false,
                novel_region: false,
                redacted_input: false,
            },
        });
    }

    let payload = ledger_payload(panel, records, &constellations)?;
    let ids = vault.put_batch_with_ingest_ledger(
        constellations,
        SubjectId::Query(blake3::hash(b"structured-ingest").as_bytes().to_vec()),
        payload.clone(),
        ActorId::Service(STRUCTURED_INGEST_ACTOR.to_string()),
    )?;
    Ok(StructuredIngestCommit {
        ids,
        readout,
        input_count: records.len(),
        panel_version: panel.version,
        measured_slot_count: active_slots.len(),
        ledger_payload_blake3: blake3::hash(&payload).to_hex().to_string(),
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
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StructuredSlotInputSource {
    StructuredRecord,
    TextField { field: String },
}

pub(crate) fn active_structured_ingest_slots(
    panel: &Panel,
) -> Result<Vec<StructuredIngestSlot<'_>>> {
    let mut slots = Vec::new();
    for slot in &panel.slots {
        if slot.state != SlotState::Active {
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
