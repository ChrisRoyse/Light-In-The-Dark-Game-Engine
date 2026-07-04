use std::collections::BTreeSet;

use calyx_aster::vault::AsterVault;
use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Clock, CxId, Modality, Panel, Result, Slot,
    SlotState, StructuredRecord,
};
use serde::Serialize;

use crate::{
    BackfillPriority, BackfillRequest, BackfillScheduler, IngestMicrobatchController, Registry,
    StructuredIngestCommit, ingest_structured_records,
};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StructuredEditReingestReport {
    pub previous_panel_version: u32,
    pub new_panel_version: u32,
    pub edited_id: CxId,
    pub commit: StructuredIngestCommit,
    pub scheduled_backfill_requests: Vec<BackfillRequest>,
}

pub fn reingest_structured_record_edit<C>(
    vault: &AsterVault<C>,
    registry: &Registry,
    scheduler: &mut BackfillScheduler,
    previous_panel: &Panel,
    next_panel: &Panel,
    record: &StructuredRecord,
    priority: BackfillPriority,
    admission: &IngestMicrobatchController,
    now_ms: u64,
) -> Result<StructuredEditReingestReport>
where
    C: Clock,
{
    let added_slots = validate_structured_edit_request(registry, previous_panel, next_panel)?;
    let commit = ingest_structured_records(
        vault,
        next_panel,
        registry,
        std::slice::from_ref(record),
        admission,
        now_ms,
    )?;
    let edited_id = commit
        .ids
        .first()
        .copied()
        .ok_or_else(|| edit_reingest_error("structured edit reingest produced no CxId"))?;
    let scheduled_backfill_requests = added_slots
        .iter()
        .map(|slot| BackfillRequest {
            slot_id: slot.slot_id,
            lens_id: slot.lens_id,
            priority,
            candidates: vec![edited_id],
        })
        .collect::<Vec<_>>();
    for request in &scheduled_backfill_requests {
        scheduler.enqueue(request.clone())?;
    }
    Ok(StructuredEditReingestReport {
        previous_panel_version: previous_panel.version,
        new_panel_version: next_panel.version,
        edited_id,
        commit,
        scheduled_backfill_requests,
    })
}

fn validate_structured_edit_request<'a>(
    registry: &Registry,
    previous_panel: &'a Panel,
    next_panel: &'a Panel,
) -> Result<Vec<&'a Slot>> {
    if previous_panel.version == 0 || next_panel.version == 0 {
        return Err(edit_reingest_error(
            "structured edit reingest requires non-zero panel versions",
        ));
    }
    if next_panel.version <= previous_panel.version {
        return Err(edit_reingest_error(format!(
            "structured edit reingest next panel version {} must be greater than previous {}",
            next_panel.version, previous_panel.version
        )));
    }
    let previous_slots = active_registered_structured_slots(
        registry,
        previous_panel,
        "structured edit reingest previous panel",
    )?;
    let next_slots = active_registered_structured_slots(
        registry,
        next_panel,
        "structured edit reingest next panel",
    )?;
    let previous_pairs = previous_slots
        .iter()
        .map(|slot| (slot.slot_id, slot.lens_id))
        .collect::<BTreeSet<_>>();
    Ok(next_slots
        .into_iter()
        .filter(|slot| !previous_pairs.contains(&(slot.slot_id, slot.lens_id)))
        .collect())
}

fn active_registered_structured_slots<'a>(
    registry: &Registry,
    panel: &'a Panel,
    context: &str,
) -> Result<Vec<&'a Slot>> {
    let mut slots = Vec::new();
    for slot in &panel.slots {
        if slot.state != SlotState::Active {
            continue;
        }
        if slot.modality != Modality::Structured {
            return Err(CalyxError::lens_unreachable(format!(
                "{context} slot {} has non-structured modality {:?}",
                slot.slot_key.key(),
                slot.modality
            )));
        }
        if !registry.contains_lens(slot.lens_id) {
            return Err(CalyxError::lens_unreachable(format!(
                "{context} lens {} is not registered",
                slot.lens_id
            )));
        }
        slots.push(slot);
    }
    if slots.is_empty() {
        return Err(CalyxError::lens_unreachable(format!(
            "{context} has no active structured slots"
        )));
    }
    Ok(slots)
}

fn edit_reingest_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "provide an older structured panel, a newer structured panel, a registered active lens set, and one edited structured record",
    }
}
