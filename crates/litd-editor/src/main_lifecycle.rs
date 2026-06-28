use std::{
    env,
    fs::OpenOptions,
    io::Write,
    panic::{self, PanicHookInfo},
    path::{Path, PathBuf},
};

use tracing::{error, info};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorExitReason {
    Running,
    CloseRequested,
    FsvTargetReached,
    WindowCreateFailed,
    RendererInitFailed,
    ShellEvidenceFailed,
    RuntimeStartFailed,
    RuntimeFrameFailed,
    RenderFrameFailed,
    LoopExiting,
    EventLoopError,
    Panic,
}

impl EditorExitReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::CloseRequested => "close_requested",
            Self::FsvTargetReached => "fsv_target_reached",
            Self::WindowCreateFailed => "window_create_failed",
            Self::RendererInitFailed => "renderer_init_failed",
            Self::ShellEvidenceFailed => "shell_evidence_failed",
            Self::RuntimeStartFailed => "runtime_start_failed",
            Self::RuntimeFrameFailed => "runtime_frame_failed",
            Self::RenderFrameFailed => "render_frame_failed",
            Self::LoopExiting => "loop_exiting",
            Self::EventLoopError => "event_loop_error",
            Self::Panic => "panic",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EditorLifecycleEvidence {
    pub state: &'static str,
    pub last_exit_reason: &'static str,
    pub close_requested_count: u64,
    pub loop_exiting_seen: bool,
    pub shutdown_started_count: u64,
    pub shutdown_finished_count: u64,
    pub process_return_seen: bool,
    pub process_exit_code: &'static str,
}

#[derive(Debug, Clone)]
pub struct EditorLifecycleState {
    state: &'static str,
    last_exit_reason: EditorExitReason,
    close_requested_count: u64,
    loop_exiting_seen: bool,
    shutdown_started_count: u64,
    shutdown_finished_count: u64,
    process_return_seen: bool,
    process_exit_code: &'static str,
}

impl Default for EditorLifecycleState {
    fn default() -> Self {
        Self {
            state: "running",
            last_exit_reason: EditorExitReason::Running,
            close_requested_count: 0,
            loop_exiting_seen: false,
            shutdown_started_count: 0,
            shutdown_finished_count: 0,
            process_return_seen: false,
            process_exit_code: "running",
        }
    }
}

impl EditorLifecycleState {
    pub fn record_exit_request(&mut self, reason: EditorExitReason) {
        if reason == EditorExitReason::CloseRequested {
            self.close_requested_count += 1;
        }
        self.state = "exit_requested";
        if self.last_exit_reason == EditorExitReason::Running {
            self.last_exit_reason = reason;
        }
        info!(
            exit_reason = reason.as_str(),
            close_requested_count = self.close_requested_count,
            "editor lifecycle exit requested"
        );
    }

    pub fn record_loop_exiting(&mut self) {
        if self.last_exit_reason == EditorExitReason::Running {
            self.last_exit_reason = EditorExitReason::LoopExiting;
        }
        self.loop_exiting_seen = true;
        self.state = "loop_exiting";
        info!(
            last_exit_reason = self.last_exit_reason.as_str(),
            close_requested_count = self.close_requested_count,
            "editor event loop exiting"
        );
    }

    pub fn record_shutdown_started(&mut self, reason: EditorExitReason) {
        self.shutdown_started_count += 1;
        info!(
            exit_reason = reason.as_str(),
            shutdown_started_count = self.shutdown_started_count,
            "editor runtime shutdown started"
        );
    }

    pub fn record_shutdown_finished(&mut self, clean_shutdown: bool) {
        self.shutdown_finished_count += 1;
        info!(
            clean_shutdown,
            shutdown_finished_count = self.shutdown_finished_count,
            "editor runtime shutdown finished"
        );
    }

    pub fn record_process_return(&mut self, exit_code: &'static str) {
        self.process_return_seen = true;
        self.process_exit_code = exit_code;
        self.state = "process_returned";
        info!(
            exit_code,
            last_exit_reason = self.last_exit_reason.as_str(),
            loop_exiting_seen = self.loop_exiting_seen,
            "editor process returning"
        );
    }

    pub fn record_event_loop_error(&mut self) {
        self.record_exit_request(EditorExitReason::EventLoopError);
    }

    pub fn evidence(&self) -> EditorLifecycleEvidence {
        EditorLifecycleEvidence {
            state: self.state,
            last_exit_reason: self.last_exit_reason.as_str(),
            close_requested_count: self.close_requested_count,
            loop_exiting_seen: self.loop_exiting_seen,
            shutdown_started_count: self.shutdown_started_count,
            shutdown_finished_count: self.shutdown_finished_count,
            process_return_seen: self.process_return_seen,
            process_exit_code: self.process_exit_code,
        }
    }

    pub fn exit_requested(&self) -> bool {
        self.last_exit_reason != EditorExitReason::Running || self.state != "running"
    }

    pub fn exit_reason(&self) -> EditorExitReason {
        self.last_exit_reason
    }
}

pub fn install_panic_hook(log_path: &Path) {
    let log_path = log_path.to_path_buf();
    let default_hook = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let payload = panic_payload(info);
        let location = panic_location(info);
        error!(
            exit_reason = EditorExitReason::Panic.as_str(),
            panic_payload = %payload,
            panic_location = %location,
            "editor panic hook captured panic"
        );
        append_panic_line(&log_path, &payload, &location);
        default_hook(info);
    }));
}

pub fn run_panic_probe_from_env() {
    if env::var("LITD_EDITOR_PANIC_PROBE").ok().as_deref() == Some("1") {
        panic!("litd-editor-panic-probe");
    }
}

fn append_panic_line(log_path: &PathBuf, payload: &str, location: &str) {
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(log_path) {
        let _ = writeln!(
            file,
            "editor_panic_hook=true panic_payload={payload:?} panic_location={location:?}"
        );
    }
}

fn panic_payload(info: &PanicHookInfo<'_>) -> String {
    info.payload()
        .downcast_ref::<&str>()
        .map(|value| (*value).to_string())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "non-string panic payload".to_string())
}

fn panic_location(info: &PanicHookInfo<'_>) -> String {
    info.location()
        .map(|location| format!("{}:{}", location.file(), location.line()))
        .unwrap_or_else(|| "unknown".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_requested_records_source_of_truth_fields() {
        let mut lifecycle = EditorLifecycleState::default();
        lifecycle.record_exit_request(EditorExitReason::CloseRequested);
        lifecycle.record_loop_exiting();
        lifecycle.record_shutdown_started(EditorExitReason::CloseRequested);
        lifecycle.record_shutdown_finished(true);
        lifecycle.record_process_return("success");

        let evidence = lifecycle.evidence();
        assert_eq!(evidence.state, "process_returned");
        assert_eq!(evidence.last_exit_reason, "close_requested");
        assert_eq!(evidence.close_requested_count, 1);
        assert!(evidence.loop_exiting_seen);
        assert_eq!(evidence.shutdown_started_count, 1);
        assert_eq!(evidence.shutdown_finished_count, 1);
        assert!(evidence.process_return_seen);
        assert_eq!(evidence.process_exit_code, "success");
    }

    #[test]
    fn process_return_does_not_overwrite_causal_exit_reason() {
        let mut lifecycle = EditorLifecycleState::default();
        lifecycle.record_exit_request(EditorExitReason::FsvTargetReached);
        lifecycle.record_process_return("success");

        let evidence = lifecycle.evidence();
        assert_eq!(evidence.last_exit_reason, "fsv_target_reached");
        assert_eq!(evidence.process_exit_code, "success");
    }

    #[test]
    fn exit_requested_tracks_non_running_lifecycle_state() {
        let mut lifecycle = EditorLifecycleState::default();
        assert!(!lifecycle.exit_requested());

        lifecycle.record_exit_request(EditorExitReason::CloseRequested);
        assert!(lifecycle.exit_requested());
    }
}
