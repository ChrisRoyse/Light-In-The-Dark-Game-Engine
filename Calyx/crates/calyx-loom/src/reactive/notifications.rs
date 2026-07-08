//! Durable post-ingest notification readback helpers.

use std::collections::BTreeSet;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::AsterVault;
use calyx_core::{Clock, CxId, LedgerRef, Result};
use serde::{Deserialize, Serialize};

use super::{
    ReactiveEngine, ReactiveRowKind, ReactiveSignals, TriggerFired, decode_audit_entry,
    decode_trigger_fired, reactive_row_key,
};
use crate::error::{CALYX_REACTIVE_NOTIFICATION_INVALID_INPUT, loom_error};

/// Durable editor-facing notification report for one structured ingest ledger
/// event. The source of truth is Aster's `reactive` CF and Ledger CF; this type
/// only summarizes rows read back after evaluation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReactiveIngestNotificationReport {
    pub ingest_ledger_ref: LedgerRef,
    pub evaluated_cx_ids: Vec<CxId>,
    pub audit_rows_before: usize,
    pub audit_rows_after: usize,
    pub fired_rows_before: usize,
    pub fired_rows_after: usize,
    pub new_audit_rows: usize,
    pub new_fired_rows: usize,
    pub fired_events: Vec<TriggerFired>,
}

pub fn evaluate_post_ingest_notifications<C, S, F>(
    vault: &AsterVault<C>,
    engine: &mut ReactiveEngine,
    cx_ids: &[CxId],
    ingest_ledger_ref: LedgerRef,
    mut signals_for: F,
) -> Result<ReactiveIngestNotificationReport>
where
    C: Clock,
    S: ReactiveSignals,
    F: FnMut(CxId) -> Result<S>,
{
    if cx_ids.is_empty() {
        return Err(invalid_notification_input(
            "reactive post-ingest notifications require at least one cx id",
        ));
    }
    if engine.registry().is_empty() {
        return Err(invalid_notification_input(
            "reactive post-ingest notifications require at least one registered trigger",
        ));
    }

    let before = read_reactive_state(vault)?;
    for cx_id in cx_ids {
        let signals = signals_for(*cx_id)?;
        engine.evaluate_post_ingest_durable(vault, *cx_id, ingest_ledger_ref.clone(), &signals)?;
    }
    let after = read_reactive_state(vault)?;
    if after.audit_rows < before.audit_rows || after.fired_rows < before.fired_rows {
        return Err(invalid_notification_input(format!(
            "reactive row counts regressed: audit {} -> {}, fired {} -> {}",
            before.audit_rows, after.audit_rows, before.fired_rows, after.fired_rows
        )));
    }

    let cx_set = cx_ids.iter().copied().collect::<BTreeSet<_>>();
    let fired_events = after
        .fired_events
        .into_iter()
        .filter(|event| event.ledger_ref == ingest_ledger_ref && cx_set.contains(&event.cx_id))
        .collect::<Vec<_>>();
    Ok(ReactiveIngestNotificationReport {
        ingest_ledger_ref,
        evaluated_cx_ids: cx_ids.to_vec(),
        audit_rows_before: before.audit_rows,
        audit_rows_after: after.audit_rows,
        fired_rows_before: before.fired_rows,
        fired_rows_after: after.fired_rows,
        new_audit_rows: after.audit_rows - before.audit_rows,
        new_fired_rows: after.fired_rows - before.fired_rows,
        fired_events,
    })
}

#[derive(Default)]
struct ReactiveState {
    audit_rows: usize,
    fired_rows: usize,
    fired_events: Vec<TriggerFired>,
}

fn read_reactive_state<C: Clock>(vault: &AsterVault<C>) -> Result<ReactiveState> {
    let mut state = ReactiveState::default();
    for (key, value) in vault.scan_cf_at(vault.latest_seq(), ColumnFamily::Reactive)? {
        match reactive_row_key(&key)?.kind {
            ReactiveRowKind::Audit => {
                decode_audit_entry(&value)?;
                state.audit_rows += 1;
            }
            ReactiveRowKind::Fired => {
                state.fired_events.push(decode_trigger_fired(&value)?);
                state.fired_rows += 1;
            }
        }
    }
    Ok(state)
}

fn invalid_notification_input(message: impl Into<String>) -> calyx_core::CalyxError {
    loom_error(CALYX_REACTIVE_NOTIFICATION_INVALID_INPUT, message)
}
