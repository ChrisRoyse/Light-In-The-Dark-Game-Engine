use calyx_core::{CalyxError, Slot};
use calyx_registry::LensRuntime;

use super::super::{template_store, template_store::TemplateLensProgress};
use super::errors::runtime_detail;
use super::preflight::WarmLensTask;
use super::{PROGRESS_SCHEMA, SharedProgressLog, WarmProbeReport, WarmProgressRecord};
use crate::cmd::vault::now_ms;
use crate::error::{CliError, CliResult};
use crate::lens_commands::support::runtime_name;

pub(super) fn append_shared_progress(
    progress_log: &SharedProgressLog,
    record: &WarmProgressRecord,
) -> CliResult {
    let Some(log) = progress_log else {
        return Ok(());
    };
    let log = log.lock().map_err(|_| {
        CliError::from(CalyxError::lens_unreachable(
            "warm progress log mutex was poisoned",
        ))
    })?;
    log.append(record)
}

pub(super) fn task_progress_record(
    selector: &str,
    phase: &'static str,
    task: &WarmLensTask,
) -> WarmProgressRecord {
    registration_progress_record(
        selector,
        TemplateLensProgress {
            phase,
            ordinal: task.position,
            total: task.total,
            slot_key: task.lens.slot_key.clone(),
            lens_name: task.lens.lens_name.clone(),
            lens_id: task.lens.lens_id.to_string(),
            runtime_lens_id: task.lens.runtime_lens_id.map(|id| id.to_string()),
            runtime: task.lens.runtime.clone(),
            modality: format!("{:?}", task.lens.modality),
            shape: format!("{:?}", task.lens.shape),
            placement: format!("{:?}", task.lens.placement),
            manifest: task.lens.manifest.clone(),
        },
    )
}

pub(super) fn emit_registration_progress_shared(
    progress_log: &SharedProgressLog,
    selector: &str,
    phase: &'static str,
    ordinal: usize,
    total: usize,
    lens: &template_store::TemplateLensRef,
    elapsed_ms: Option<u128>,
) -> CliResult {
    let mut record = registration_progress_record(
        selector,
        TemplateLensProgress {
            phase,
            ordinal,
            total,
            slot_key: lens.slot_key.clone(),
            lens_name: lens.lens_name.clone(),
            lens_id: lens.lens_id.to_string(),
            runtime_lens_id: lens.runtime_lens_id.map(|id| id.to_string()),
            runtime: lens.runtime.clone(),
            modality: format!("{:?}", lens.modality),
            shape: format!("{:?}", lens.shape),
            placement: format!("{:?}", lens.placement),
            manifest: lens.manifest.clone(),
        },
    );
    record.elapsed_ms = elapsed_ms;
    append_shared_progress(progress_log, &record)
}

pub(super) fn prime_progress_record(
    template: &str,
    phase: &str,
    ordinal: usize,
    total: usize,
    lens: &template_store::TemplateLensRef,
    runtime_lens_id: calyx_core::LensId,
    runtime: &LensRuntime,
) -> WarmProgressRecord {
    let mut record = base_progress_record(template, phase);
    record.ordinal = Some(ordinal);
    record.total = Some(total);
    record.key = Some(lens.slot_key.clone());
    record.lens_id = Some(lens.lens_id.to_string());
    record.runtime_lens_id = Some(runtime_lens_id.to_string());
    record.lens_name = Some(lens.lens_name.clone());
    record.runtime = Some(runtime_name(runtime).to_string());
    record.runtime_detail = Some(runtime_detail(runtime));
    record.modality = Some(format!("{:?}", lens.modality));
    record.shape = Some(format!("{:?}", lens.shape));
    record.placement = Some(format!("{:?}", lens.placement));
    record.manifest = Some(lens.manifest.clone());
    record
}

pub(super) fn prime_error_record(
    template: &str,
    ordinal: usize,
    total: usize,
    lens: &template_store::TemplateLensRef,
    runtime_lens_id: calyx_core::LensId,
    runtime: &LensRuntime,
    elapsed_ms: u128,
    error_code: String,
    error_message: String,
) -> WarmProgressRecord {
    let mut record = prime_progress_record(
        template,
        "prime_error",
        ordinal,
        total,
        lens,
        runtime_lens_id,
        runtime,
    );
    record.elapsed_ms = Some(elapsed_ms);
    record.error_code = Some(error_code);
    record.error_message = Some(error_message);
    record
}
pub(super) fn run_progress_record(template: &str, phase: &str) -> WarmProgressRecord {
    base_progress_record(template, phase)
}

pub(super) fn registration_progress_record(
    template: &str,
    event: TemplateLensProgress,
) -> WarmProgressRecord {
    let mut record = base_progress_record(template, event.phase);
    record.ordinal = Some(event.ordinal);
    record.total = Some(event.total);
    record.key = Some(event.slot_key);
    record.lens_id = Some(event.lens_id);
    record.runtime_lens_id = event.runtime_lens_id;
    record.lens_name = Some(event.lens_name);
    record.runtime = Some(event.runtime);
    record.modality = Some(event.modality);
    record.shape = Some(event.shape);
    record.placement = Some(event.placement);
    record.manifest = Some(event.manifest);
    record
}

pub(super) fn probe_progress_record(
    template: &str,
    phase: &str,
    ordinal: usize,
    total: usize,
    slot: &Slot,
    spec_name: &str,
    runtime: &LensRuntime,
    elapsed_ms: Option<u128>,
    error: Option<(&str, &str)>,
) -> WarmProgressRecord {
    let mut record =
        slot_progress_record(template, phase, ordinal, total, slot, spec_name, runtime);
    record.elapsed_ms = elapsed_ms;
    if let Some((code, message)) = error {
        record.error_code = Some(code.to_string());
        record.error_message = Some(message.to_string());
    }
    record
}

pub(super) fn probe_ok_record(
    template: &str,
    ordinal: usize,
    total: usize,
    slot: &Slot,
    spec_name: &str,
    runtime: &LensRuntime,
    report: &WarmProbeReport,
) -> WarmProgressRecord {
    let mut record = slot_progress_record(
        template, "probe_ok", ordinal, total, slot, spec_name, runtime,
    );
    record.elapsed_ms = Some(report.elapsed_ms);
    record.vector_kind = Some(report.vector_kind);
    record.vector_len = Some(report.vector_len);
    record.norm = Some(report.norm);
    record.first_values = Some(report.first_values.clone());
    record
}

fn slot_progress_record(
    template: &str,
    phase: &str,
    ordinal: usize,
    total: usize,
    slot: &Slot,
    spec_name: &str,
    runtime: &LensRuntime,
) -> WarmProgressRecord {
    let mut record = base_progress_record(template, phase);
    record.ordinal = Some(ordinal);
    record.total = Some(total);
    record.slot = Some(slot.slot_id.get());
    record.key = Some(slot.slot_key.key().to_string());
    record.lens_id = Some(slot.lens_id.to_string());
    record.spec_name = Some(spec_name.to_string());
    record.runtime = Some(runtime_name(runtime).to_string());
    record.runtime_detail = Some(runtime_detail(runtime));
    record.modality = Some(format!("{:?}", slot.modality));
    record.shape = Some(format!("{:?}", slot.shape));
    record.placement = Some(format!("{:?}", slot.resource.placement));
    record
}

fn base_progress_record(template: &str, phase: &str) -> WarmProgressRecord {
    WarmProgressRecord {
        schema: PROGRESS_SCHEMA,
        timestamp_ms: now_ms(),
        process_id: std::process::id(),
        template_selector: template.to_string(),
        phase: phase.to_string(),
        ordinal: None,
        total: None,
        slot: None,
        key: None,
        lens_id: None,
        runtime_lens_id: None,
        lens_name: None,
        spec_name: None,
        runtime: None,
        runtime_detail: None,
        modality: None,
        shape: None,
        placement: None,
        manifest: None,
        elapsed_ms: None,
        lens_count: None,
        semantic_lens_count: None,
        declared_template_vram_mib: None,
        estimated_resident_vram_mib: None,
        max_resident_vram_mib: None,
        resident_overhead_multiplier: None,
        load_parallelism: None,
        vector_kind: None,
        vector_len: None,
        norm: None,
        first_values: None,
        error_code: None,
        error_message: None,
        remediation: None,
    }
}
