use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use calyx_core::{CalyxError, Modality, Placement, SlotShape};
use serde::Serialize;

use crate::cmd::vault::now_ms;
use crate::error::{CliError, CliResult};
use crate::output::print_json;

mod args;
mod errors;
mod preflight;
mod prepare;
mod probe;
mod progress;
#[cfg(test)]
mod tests;

use args::{calyx_home, derive_progress_path, source_of_truth, write_report};
use preflight::{
    MultimodalGpuWorkerShutdownGuard, build_warm_template_panel, default_load_parallelism,
    multiplier_to_f32, warm_preflight,
};
use probe::{content_slots, probe_panel};
use progress::{append_shared_progress, run_progress_record};
const SCHEMA: &str = "calyx-panel-warm-v1";
const PROGRESS_SCHEMA: &str = "calyx-panel-warm-progress-v1";
const DEFAULT_MAX_RESIDENT_VRAM_MIB: u64 = 22 * 1024;
const DEFAULT_RESIDENT_OVERHEAD_MULTIPLIER_MILLI: u64 = 2100;
const DEFAULT_MAX_LOAD_SECS: u64 = 60;
const DEFAULT_LOAD_PARALLELISM: usize = 8;
const WARM_VRAM_BUDGET: &str = "CALYX_PANEL_WARM_VRAM_BUDGET";
const WARM_TIMEOUT: &str = "CALYX_PANEL_WARM_TIMEOUT";

#[derive(Debug, Default)]
struct Flags {
    home: Option<PathBuf>,
    template: Option<String>,
    hold_secs: u64,
    out: Option<PathBuf>,
    progress_out: Option<PathBuf>,
    max_resident_vram_mib: Option<u64>,
    resident_overhead_multiplier_milli: Option<u64>,
    max_load_secs: Option<u64>,
    load_parallelism: Option<usize>,
}

#[derive(Serialize)]
struct WarmReport {
    schema: &'static str,
    source_of_truth: String,
    home: PathBuf,
    template_selector: String,
    template_source: String,
    process_id: u32,
    hold_secs: u64,
    registry_resident_while_holding: bool,
    registry_residency_scope: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    progress_log: Option<PathBuf>,
    max_resident_vram_mib: u64,
    declared_template_vram_mib: u64,
    resident_overhead_multiplier: f32,
    estimated_resident_vram_mib: u64,
    max_load_secs: u64,
    load_parallelism: usize,
    load_ms: u128,
    probe_ms: u128,
    slot_count: usize,
    content_lens_count: usize,
    registry_lens_count: usize,
    registered_lenses_added: usize,
    gpu_content_lens_count: usize,
    cpu_content_lens_count: usize,
    warmed_lens_count: usize,
    a37_gate_eligible: bool,
    a37_status: String,
    probes: Vec<WarmProbeReport>,
}

#[derive(Serialize)]
struct WarmProgressRecord {
    schema: &'static str,
    timestamp_ms: u64,
    process_id: u32,
    template_selector: String,
    phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    ordinal: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    total: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    slot: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lens_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    runtime_lens_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lens_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    spec_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    runtime: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    runtime_detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    modality: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shape: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    placement: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    manifest: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    elapsed_ms: Option<u128>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lens_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    semantic_lens_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    declared_template_vram_mib: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    estimated_resident_vram_mib: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_resident_vram_mib: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    resident_overhead_multiplier: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    load_parallelism: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vector_kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vector_len: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    norm: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    first_values: Option<Vec<f32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    remediation: Option<String>,
}

#[derive(Clone)]
struct WarmProgressLog {
    path: PathBuf,
}

type SharedProgressLog = Option<Arc<Mutex<WarmProgressLog>>>;

impl WarmProgressLog {
    fn create(path: PathBuf) -> CliResult<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, b"")?;
        Ok(Self { path })
    }

    fn append(&self, record: &WarmProgressRecord) -> CliResult {
        let line = serde_json::to_string(record)?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(line.as_bytes())?;
        file.write_all(b"\n")?;
        file.flush()?;
        file.sync_data()?;
        eprintln!("{line}");
        Ok(())
    }
}

#[derive(Serialize)]
struct WarmProbeReport {
    slot: u16,
    key: String,
    lens_id: String,
    spec_name: String,
    runtime: &'static str,
    runtime_detail: String,
    modality: Modality,
    shape: SlotShape,
    placement: Placement,
    vector_kind: &'static str,
    vector_len: usize,
    norm: f32,
    first_values: Vec<f32>,
    elapsed_ms: u128,
}

struct WarmPreflight {
    lens_count: usize,
    declared_template_vram_mib: u64,
    estimated_resident_vram_mib: u64,
}

struct WarmLoadLimit {
    started: Instant,
    max_load_secs: u64,
}

impl WarmLoadLimit {
    fn new(max_load_secs: u64) -> Self {
        Self {
            started: Instant::now(),
            max_load_secs,
        }
    }

    fn recv<T>(
        &self,
        rx: &mpsc::Receiver<T>,
        selector: &str,
        phase: &'static str,
        completed: usize,
        total: usize,
        load_parallelism: usize,
        progress_log: &SharedProgressLog,
    ) -> CliResult<T> {
        if self.max_load_secs == 0 {
            return rx.recv().map_err(|_| {
                CliError::from(CalyxError::lens_unreachable(format!(
                    "panel warm worker channel closed during {phase}; completed={completed}/{total}"
                )))
            });
        }
        match self.remaining() {
            Some(remaining) if !remaining.is_zero() => rx.recv_timeout(remaining).map_err(|err| {
                match err {
                    mpsc::RecvTimeoutError::Timeout => self.timeout_error(
                        selector,
                        phase,
                        completed,
                        total,
                        load_parallelism,
                        progress_log,
                    ),
                    mpsc::RecvTimeoutError::Disconnected => {
                        CliError::from(CalyxError::lens_unreachable(format!(
                            "panel warm worker channel closed during {phase}; completed={completed}/{total}"
                        )))
                    }
                }
            }),
            _ => Err(self.timeout_error(
                selector,
                phase,
                completed,
                total,
                load_parallelism,
                progress_log,
            )),
        }
    }

    fn remaining(&self) -> Option<Duration> {
        if self.max_load_secs == 0 {
            return None;
        }
        Duration::from_secs(self.max_load_secs).checked_sub(self.started.elapsed())
    }

    fn elapsed_ms(&self) -> u128 {
        self.started.elapsed().as_millis()
    }

    fn timeout_error(
        &self,
        selector: &str,
        phase: &'static str,
        completed: usize,
        total: usize,
        load_parallelism: usize,
        progress_log: &SharedProgressLog,
    ) -> CliError {
        let elapsed_ms = self.elapsed_ms();
        let message = format!(
            "panel warm readiness exceeded {max}s during {phase}; completed={completed}/{total}; \
             load_parallelism={load_parallelism}; elapsed_ms={elapsed_ms}; all configured lenses \
             must prepare and complete warmup inference inside the global readiness deadline",
            max = self.max_load_secs,
        );
        let mut record = run_progress_record(selector, "load_timeout");
        record.elapsed_ms = Some(elapsed_ms);
        record.lens_count = Some(total);
        record.load_parallelism = Some(load_parallelism);
        record.error_code = Some(WARM_TIMEOUT.to_string());
        record.error_message = Some(message.clone());
        record.remediation = Some(
            "increase bounded load parallelism only if VRAM remains under cap, optimize or replace \
             slow lenses, or start the resident warm service once"
                .to_string(),
        );
        let _ = append_shared_progress(progress_log, &record);
        CliError::from(CalyxError {
            code: WARM_TIMEOUT,
            message,
            remediation: "increase bounded load parallelism only if VRAM remains under cap, optimize or replace slow lenses, or start the resident warm service once",
        })
    }
}

pub(super) fn run(args: &[String]) -> CliResult {
    let _worker_shutdown = MultimodalGpuWorkerShutdownGuard;
    let flags = Flags::parse(args)?;
    let max_resident_vram_mib = flags
        .max_resident_vram_mib
        .unwrap_or(DEFAULT_MAX_RESIDENT_VRAM_MIB);
    let resident_overhead_multiplier_milli = flags
        .resident_overhead_multiplier_milli
        .unwrap_or(DEFAULT_RESIDENT_OVERHEAD_MULTIPLIER_MILLI);
    let max_load_secs = flags.max_load_secs.unwrap_or(DEFAULT_MAX_LOAD_SECS);
    let home = match flags.home {
        Some(home) => home,
        None => calyx_home()?,
    };
    let template = flags
        .template
        .ok_or_else(|| CliError::usage("calyx panel warm requires --template <name-or-id>"))?;
    let progress_path = flags
        .progress_out
        .clone()
        .or_else(|| flags.out.as_deref().map(derive_progress_path));
    let progress_log = progress_path.map(WarmProgressLog::create).transpose()?;
    let shared_progress_log = progress_log
        .as_ref()
        .map(|log| Arc::new(Mutex::new(log.clone())));
    if let Some(log) = &progress_log {
        log.append(&run_progress_record(&template, "run_start"))?;
    }
    let preflight = warm_preflight(
        &home,
        &template,
        max_resident_vram_mib,
        resident_overhead_multiplier_milli,
        progress_log.as_ref(),
    )?;
    let load_parallelism = flags
        .load_parallelism
        .unwrap_or_else(|| default_load_parallelism(preflight.lens_count));
    let load_limit = WarmLoadLimit::new(max_load_secs);

    let load_started = Instant::now();
    let build = build_warm_template_panel(
        &home,
        &template,
        now_ms(),
        &shared_progress_log,
        &load_limit,
        load_parallelism,
    )?;
    let load_ms = load_started.elapsed().as_millis();
    if let Some(log) = &progress_log {
        log.append(&run_progress_record(&template, "load_ok"))?;
    }

    let probe_started = Instant::now();
    let probes = probe_panel(&build, progress_log.as_ref(), &template)?;
    let probe_ms = probe_started.elapsed().as_millis();
    if let Some(log) = &progress_log {
        log.append(&run_progress_record(&template, "probe_ok"))?;
    }

    let gpu_content_lens_count = content_slots(&build)
        .filter(|slot| slot.resource.placement == Placement::Gpu)
        .count();
    let content_lens_count = content_slots(&build).count();
    let report = WarmReport {
        schema: SCHEMA,
        source_of_truth: source_of_truth(&home, &build.template_id),
        home,
        template_selector: template.clone(),
        template_source: format!("saved:{}:{}", build.template_name, build.template_id),
        process_id: std::process::id(),
        hold_secs: flags.hold_secs,
        registry_resident_while_holding: flags.hold_secs > 0,
        registry_residency_scope: "cli_process_only",
        progress_log: progress_log.as_ref().map(|log| log.path.clone()),
        max_resident_vram_mib,
        declared_template_vram_mib: preflight.declared_template_vram_mib,
        resident_overhead_multiplier: multiplier_to_f32(resident_overhead_multiplier_milli),
        estimated_resident_vram_mib: preflight.estimated_resident_vram_mib,
        max_load_secs,
        load_parallelism,
        load_ms,
        probe_ms,
        slot_count: build.panel.slots.len(),
        content_lens_count,
        registry_lens_count: build.registry.lens_snapshots().len(),
        registered_lenses_added: build.registered_lenses_added,
        gpu_content_lens_count,
        cpu_content_lens_count: content_lens_count.saturating_sub(gpu_content_lens_count),
        warmed_lens_count: probes.len(),
        a37_gate_eligible: build.a37_gate_eligible,
        a37_status: build.a37_status.clone(),
        probes,
    };

    if let Some(path) = flags.out {
        write_report(&path, &report)?;
    }
    print_json(&report)?;

    if flags.hold_secs > 0 {
        if let Some(log) = &progress_log {
            log.append(&run_progress_record(&template, "hold_start"))?;
        }
        thread::sleep(Duration::from_secs(flags.hold_secs));
        if let Some(log) = &progress_log {
            log.append(&run_progress_record(&template, "hold_ok"))?;
        }
    }
    Ok(())
}
