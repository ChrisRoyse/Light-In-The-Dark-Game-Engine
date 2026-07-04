use std::collections::BTreeMap;

use calyx_aster::vault::AsterVault;
use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Clock, CxId, Modality, Panel, Result, Slot,
    SlotState, StructuredRecord,
};
use serde::Serialize;

use crate::{
    IngestMicrobatchController, Registry, StructuredIngestCommit, ingest_structured_records,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct StructuredWorldIngestConfig {
    pub max_records_per_microbatch: usize,
}

impl StructuredWorldIngestConfig {
    pub const fn new(max_records_per_microbatch: usize) -> Self {
        Self {
            max_records_per_microbatch,
        }
    }
}

impl Default for StructuredWorldIngestConfig {
    fn default() -> Self {
        Self::new(256)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StructuredWorldDomainBatch {
    pub domain: String,
    pub panel: Panel,
    pub records: Vec<StructuredRecord>,
}

impl StructuredWorldDomainBatch {
    pub fn new(domain: impl Into<String>, panel: Panel, records: Vec<StructuredRecord>) -> Self {
        Self {
            domain: domain.into(),
            panel,
            records,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StructuredWorldIngestReport {
    pub total_records: usize,
    pub total_microbatches: usize,
    pub total_ids: usize,
    pub domains: BTreeMap<String, StructuredWorldDomainReport>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StructuredWorldDomainReport {
    pub domain: String,
    pub record_count: usize,
    pub microbatch_count: usize,
    pub committed_ids: Vec<CxId>,
    pub entity_counts: BTreeMap<String, usize>,
    pub measured_slots_per_microbatch: Vec<usize>,
    pub ledger_payload_blake3: Vec<String>,
}

impl StructuredWorldDomainReport {
    fn new(domain: &str) -> Self {
        Self {
            domain: domain.to_string(),
            record_count: 0,
            microbatch_count: 0,
            committed_ids: Vec::new(),
            entity_counts: BTreeMap::new(),
            measured_slots_per_microbatch: Vec::new(),
            ledger_payload_blake3: Vec::new(),
        }
    }

    fn add_records(&mut self, records: &[StructuredRecord], commit: StructuredIngestCommit) {
        self.record_count += records.len();
        self.microbatch_count += 1;
        self.committed_ids.extend(commit.ids);
        self.measured_slots_per_microbatch
            .push(commit.measured_slot_count);
        self.ledger_payload_blake3
            .push(commit.ledger_payload_blake3);
        for record in records {
            *self
                .entity_counts
                .entry(record.entity_type.clone())
                .or_default() += 1;
        }
    }
}

pub fn ingest_structured_world_batches<C>(
    vault: &AsterVault<C>,
    registry: &Registry,
    batches: &[StructuredWorldDomainBatch],
    config: StructuredWorldIngestConfig,
    admission: &IngestMicrobatchController,
    now_ms: u64,
) -> Result<StructuredWorldIngestReport>
where
    C: Clock,
{
    validate_world_batches(registry, batches, config)?;
    let mut report = StructuredWorldIngestReport {
        total_records: 0,
        total_microbatches: 0,
        total_ids: 0,
        domains: BTreeMap::new(),
    };
    let mut microbatch_index = 0u64;
    for batch in batches {
        for records in batch.records.chunks(config.max_records_per_microbatch) {
            let commit = ingest_structured_records(
                vault,
                &batch.panel,
                registry,
                records,
                admission,
                now_ms.saturating_add(microbatch_index),
            )?;
            let domain = report
                .domains
                .entry(batch.domain.clone())
                .or_insert_with(|| StructuredWorldDomainReport::new(&batch.domain));
            domain.add_records(records, commit);
            report.total_records += records.len();
            report.total_microbatches += 1;
            microbatch_index = microbatch_index.saturating_add(1);
        }
    }
    report.total_ids = report
        .domains
        .values()
        .map(|domain| domain.committed_ids.len())
        .sum();
    Ok(report)
}

fn validate_world_batches(
    registry: &Registry,
    batches: &[StructuredWorldDomainBatch],
    config: StructuredWorldIngestConfig,
) -> Result<()> {
    if config.max_records_per_microbatch == 0 {
        return Err(world_ingest_error(
            "structured world ingest max_records_per_microbatch must be greater than zero",
        ));
    }
    if batches.is_empty() {
        return Err(world_ingest_error(
            "structured world ingest requires at least one domain batch",
        ));
    }
    for batch in batches {
        validate_domain_batch_shape(batch)?;
        validate_domain_panel(registry, &batch.panel)?;
    }
    Ok(())
}

fn validate_domain_batch_shape(batch: &StructuredWorldDomainBatch) -> Result<()> {
    if batch.domain.trim().is_empty() {
        return Err(world_ingest_error(
            "structured world ingest domain must be non-empty",
        ));
    }
    if batch.records.is_empty() {
        return Err(world_ingest_error(format!(
            "structured world ingest domain {} has no records",
            batch.domain
        )));
    }
    Ok(())
}

fn validate_domain_panel(registry: &Registry, panel: &Panel) -> Result<()> {
    if panel.version == 0 {
        return Err(world_ingest_error(
            "structured world ingest panel version must be greater than zero",
        ));
    }
    let active_slots = active_structured_slots(panel)?;
    for slot in active_slots {
        if !registry.contains_lens(slot.lens_id) {
            return Err(CalyxError::lens_unreachable(format!(
                "structured world ingest lens {} is not registered",
                slot.lens_id
            )));
        }
    }
    Ok(())
}

fn active_structured_slots(panel: &Panel) -> Result<Vec<&Slot>> {
    let mut slots = Vec::new();
    for slot in &panel.slots {
        if slot.state != SlotState::Active {
            continue;
        }
        if slot.modality != Modality::Structured {
            return Err(CalyxError::lens_unreachable(format!(
                "structured world ingest panel slot {} has non-structured modality {:?}",
                slot.slot_key.key(),
                slot.modality
            )));
        }
        slots.push(slot);
    }
    if slots.is_empty() {
        return Err(CalyxError::lens_unreachable(
            "structured world ingest panel has no active structured slots",
        ));
    }
    Ok(slots)
}

fn world_ingest_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "provide non-empty domain batches, versioned structured panels, and bounded microbatch settings",
    }
}
