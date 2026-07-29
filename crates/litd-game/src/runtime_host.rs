use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use litd_engine::{
    EngineError,
    app::{AppFrameStats, AppRuntime},
    game_package::RuntimePackageReadback,
    input::{ABILITY_SLOT_ACTIONS, ACTION_CAMERA_FORWARD, ACTION_CONFIRM, InputState},
    performance_quality::GraphicsQualitySettings,
    render::{FrameStats, RendererInfo},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId},
};

use crate::{
    replay_viewer::{ReplayViewer, ReplayViewerSnapshot},
    replay_viewer_input::ReplayViewerInput,
    runtime_audio::GameRuntimeAudio,
    runtime_host_module::{GameRuntimeModule, RuntimeCounters, runtime_host_error},
    runtime_renderer::GameRuntimeRenderer,
    runtime_state::{
        RuntimeHostState, RuntimeHostStateParts, RuntimeHostStateReadback, RuntimeInputSnapshot,
        build_runtime_host_state, normalize_state_path,
    },
    runtime_state_writer::RuntimeStateWriter,
};

const WINDOW_PREFIX: &str = "Light in the Dark Runtime";
const DEFAULT_WIDTH: f64 = 1280.0;
const DEFAULT_HEIGHT: f64 = 720.0;
const MIN_WIDTH: f64 = 640.0;
const MIN_HEIGHT: f64 = 360.0;
/// Cadence for the per-frame runtime-state heartbeat write. State transitions
/// are always persisted immediately; between transitions the "running" state is
/// persisted at most this often, off the render thread (#1460).
const STATE_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(1);

include!("runtime_host_entry.rs");
include!("runtime_host_finalize.rs");
include!("runtime_host_replay.rs");

struct RuntimeHostApp {
    package: RuntimePackageReadback,
    max_frames: Option<u64>,
    runtime: AppRuntime,
    input: InputState,
    counters: Arc<RuntimeCounters>,
    renderer: Option<GameRuntimeRenderer>,
    audio: GameRuntimeAudio,
    quality: Option<GraphicsQualitySettings>,
    last_app_frame: Option<AppFrameStats>,
    last_render_frame: Option<FrameStats>,
    last_renderer_info: Option<RendererInfo>,
    last_state: Option<RuntimeHostState>,
    last_state_readback: Option<RuntimeHostStateReadback>,
    state_writer: Option<RuntimeStateWriter>,
    last_heartbeat: Instant,
    next_frame_at: Instant,
    gpu_validation: bool,
    window_visible: bool,
    replay_viewer: Option<ReplayViewer>,
    replay_input: Option<ReplayViewerInput>,
    last_replay_snapshot: Option<ReplayViewerSnapshot>,
    /// One-shot ability-slot inject for #1894 FSV (see `RuntimeHostConfig`).
    inject_ability_mask: Option<u8>,
    exit_requested: bool,
    failed: bool,
    failure_reason: Option<String>,
}

impl RuntimeHostApp {
    fn new(
        package: RuntimePackageReadback,
        config: RuntimeHostConfig,
    ) -> Result<Self, EngineError> {
        let counters = Arc::new(RuntimeCounters::default());
        let mut runtime = AppRuntime::default();
        let replay_viewer = build_replay_viewer(&package, config.replay.as_ref())?;
        if replay_viewer.is_none() {
            runtime
                .modules_mut()
                .register(GameRuntimeModule::from_package(
                    Arc::clone(&counters),
                    &package,
                )?)?;
        }
        let replay_input = replay_viewer.as_ref().map(|_| ReplayViewerInput::new());
        let audio = GameRuntimeAudio::from_package(&package)?;
        let runtime_state_path = config
            .runtime_state_path
            .map(normalize_state_path)
            .transpose()?;
        if let Some(quality) = config.quality {
            quality.validate()?;
        }
        let state_writer = match &runtime_state_path {
            Some(path) => Some(RuntimeStateWriter::spawn(path.clone())?),
            None => None,
        };
        let now = Instant::now();
        Ok(Self {
            package,
            max_frames: config.max_frames,
            runtime,
            // #1892: RTS play defaults (edge-scroll/MMB/wheel) — not editor WASD.
            input: InputState::with_rts_play_defaults(),
            counters,
            renderer: None,
            audio,
            quality: config.quality,
            last_app_frame: None,
            last_render_frame: None,
            last_renderer_info: None,
            last_state: None,
            last_state_readback: None,
            state_writer,
            last_heartbeat: now,
            next_frame_at: now,
            gpu_validation: config.gpu_validation,
            window_visible: config.window_visible,
            replay_viewer,
            replay_input,
            last_replay_snapshot: None,
            inject_ability_mask: config.inject_ability_mask,
            exit_requested: false,
            failed: false,
            failure_reason: None,
        })
    }

    fn start_runtime(&mut self, event_loop: &ActiveEventLoop) -> bool {
        match self.runtime.start() {
            Ok(report) => {
                tracing::info!(
                    module_count = report.module_count,
                    module_start_calls = report.module_start_calls,
                    package_id = %self.package.package_id,
                    "litd-game runtime app started"
                );
                if let Err(error) = self.audio.start() {
                    self.fail_and_exit(event_loop, format!("audio start failed: {error}"));
                    return false;
                }
                true
            }
            Err(error) => {
                self.fail_and_exit(event_loop, format!("runtime start failed: {error}"));
                false
            }
        }
    }

    fn shutdown_runtime(&mut self) {
        match self.runtime.shutdown() {
            Ok(report) => {
                tracing::info!(
                    clean_shutdown = report.clean_shutdown,
                    module_shutdown_calls = report.module_shutdown_calls,
                    package_id = %self.package.package_id,
                    "litd-game runtime app stopped"
                );
            }
            Err(error) => {
                tracing::error!(
                    error = %error,
                    code = "LITD-GAME-RUNTIME-SHUTDOWN",
                    "litd-game runtime shutdown failed"
                );
                self.failed = true;
                self.failure_reason = Some(format!("runtime shutdown failed: {error}"));
            }
        }
    }

    fn exit_cleanly(&mut self, event_loop: &ActiveEventLoop) {
        if self.exit_requested {
            return;
        }
        self.exit_requested = true;
        self.shutdown_runtime();
        if let Err(error) = self.write_state("closed", None) {
            self.failed = true;
            self.failure_reason = Some(error.to_string());
        }
        // The writer is flushed and stopped in `exiting`, after the terminal
        // "exited" transition is persisted.
        event_loop.exit();
    }

    fn fail_and_exit(&mut self, event_loop: &ActiveEventLoop, reason: String) {
        if self.exit_requested {
            return;
        }
        self.exit_requested = true;
        tracing::error!(
            package_id = %self.package.package_id,
            reason = %reason,
            code = "LITD-GAME-RUNTIME-FAILED",
            "litd-game runtime host failed closed"
        );
        self.failed = true;
        self.failure_reason = Some(reason.clone());
        self.shutdown_runtime();
        let _ = self.write_state("failed", Some(reason));
        event_loop.exit();
    }

    fn build_state(&self, status: &'static str, last_error: Option<String>) -> RuntimeHostState {
        let input = RuntimeInputSnapshot {
            stats: self.input.stats(),
            camera_forward_down: self.input.action_state(ACTION_CAMERA_FORWARD).down,
            confirm_down: self.input.action_state(ACTION_CONFIRM).down,
        };
        let camera = self.renderer.as_ref().map(GameRuntimeRenderer::camera);
        // #1485 finding 3: build world evidence ON DEMAND (heartbeat/transition cadence), not per frame.
        let world_evidence = self.renderer.as_ref().and_then(|r| r.frame_evidence());
        build_runtime_host_state(RuntimeHostStateParts {
            status,
            package: &self.package,
            counters: self.counters.snapshot(),
            input,
            app_frame: self.last_app_frame.as_ref(),
            render_frame: self.last_render_frame.as_ref(),
            renderer: self.last_renderer_info.as_ref(),
            world: world_evidence.as_ref(),
            audio: Some(self.audio.state()),
            camera,
            quality: self.quality,
            last_error,
        })
    }

    /// Persist a state TRANSITION synchronously (through the writer thread), with
    /// the full write→readback→hash discipline, and capture the verified readback.
    /// Transitions are rare (accepted/running/closed/failed/exited), so blocking
    /// here does not touch the per-frame path.
    fn write_state(
        &mut self,
        status: &'static str,
        last_error: Option<String>,
    ) -> Result<(), EngineError> {
        let state = self.build_state(status, last_error);
        if let Some(writer) = &self.state_writer {
            let readback = writer.persist_blocking(state.clone())?;
            self.last_state_readback = Some(readback);
        }
        self.last_state = Some(state);
        self.last_heartbeat = Instant::now();
        Ok(())
    }

    /// Per-frame heartbeat: surface any async-writer failure loudly, and persist a
    /// "running" snapshot at most once per [`STATE_HEARTBEAT_INTERVAL`], off the
    /// render thread. When no state path is configured this is a no-op.
    fn heartbeat(&mut self) -> Result<(), EngineError> {
        if let Some(writer) = &self.state_writer
            && let Some(error) = writer.take_error()
        {
            return Err(error);
        }
        if self.state_writer.is_some() && self.last_heartbeat.elapsed() >= STATE_HEARTBEAT_INTERVAL
        {
            let state = self.build_state("running", None);
            if let Some(writer) = &self.state_writer {
                writer.persist_async(state.clone())?;
            }
            self.last_state = Some(state);
            self.last_heartbeat = Instant::now();
        }
        Ok(())
    }

    fn frame_interval(&self, now: Instant) -> Duration {
        self.runtime
            .sleep_hint(now)
            .min(GameRuntimeRenderer::frame_duration_hint())
    }

    fn draw_frame(&mut self, event_loop: &ActiveEventLoop) -> bool {
        let replay_frame = match self.advance_replay_frame() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.fail_and_exit(event_loop, error.to_string());
                return false;
            }
        };
        if replay_frame.is_none() {
            self.queue_ability_slot_presses();
            if let Some(mask) = self.inject_ability_mask.take() {
                tracing::info!(
                    code = "LITD-ABILITY-SLOT-INJECT",
                    mask,
                    "FSV inject of ability-slot mask for #1894 cast path"
                );
                self.counters.queue_ability_slots(mask);
            }
        }
        let app_frame = match self.runtime.frame(Instant::now()) {
            Ok(stats) => stats,
            Err(error) => {
                self.fail_and_exit(event_loop, format!("runtime frame failed: {error}"));
                return false;
            }
        };
        let Some(renderer) = self.renderer.as_mut() else {
            self.fail_and_exit(event_loop, "renderer missing during redraw".to_string());
            return false;
        };
        renderer.set_replay_presentation(replay_frame.as_ref());
        let (render_frame, renderer_info) =
            match renderer.render_frame(&mut self.input, &self.counters) {
                Ok(frame) => frame,
                Err(error) => {
                    self.fail_and_exit(event_loop, format!("render frame failed: {error}"));
                    return false;
                }
            };
        self.last_app_frame = Some(app_frame);
        self.last_render_frame = Some(render_frame);
        self.last_renderer_info = Some(renderer_info);
        if let Some(before_render) = replay_frame.as_ref()
            && let Err(error) = self.verify_replay_presentation_unchanged(before_render)
        {
            self.fail_and_exit(event_loop, error.to_string());
            return false;
        }
        if let Err(error) = self.heartbeat() {
            self.fail_and_exit(event_loop, error.to_string());
            return false;
        }
        if self
            .max_frames
            .is_some_and(|max_frames| app_frame.frame_index >= max_frames)
        {
            self.exit_cleanly(event_loop);
            return false;
        }
        self.input.finish_frame();
        self.finish_replay_input();
        if self.replay_completed_hidden() {
            self.exit_cleanly(event_loop);
            return false;
        }
        true
    }
}

impl ApplicationHandler for RuntimeHostApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.renderer.is_some() {
            return;
        }
        let title = format!("{WINDOW_PREFIX} - {}", self.package.package_id);
        let attrs = Window::default_attributes()
            .with_title(title)
            .with_min_inner_size(LogicalSize::new(MIN_WIDTH, MIN_HEIGHT))
            .with_visible(false);
        let attrs = match self.quality {
            Some(quality) => attrs.with_inner_size(PhysicalSize::new(
                quality.target_width,
                quality.target_height,
            )),
            None => attrs.with_inner_size(LogicalSize::new(DEFAULT_WIDTH, DEFAULT_HEIGHT)),
        };
        let window = match event_loop.create_window(attrs) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                self.fail_and_exit(event_loop, format!("window creation failed: {error}"));
                return;
            }
        };
        let visible_window = Arc::clone(&window);
        match pollster::block_on(GameRuntimeRenderer::new(
            window,
            &self.package,
            self.quality,
            self.gpu_validation,
        )) {
            Ok(renderer) => {
                self.last_renderer_info = Some(renderer.info());
                if !self.start_runtime(event_loop) {
                    return;
                }
                if self.window_visible {
                    visible_window.set_visible(true);
                    renderer.request_redraw();
                }
                tracing::info!(
                    code = "LITD-RUNTIME-WINDOW-VISIBILITY",
                    visible = self.window_visible,
                    "Runtime window visibility applied"
                );
                self.renderer = Some(renderer);
                self.next_frame_at = Instant::now();
                if let Err(error) = self.write_state("running", None) {
                    self.fail_and_exit(event_loop, error.to_string());
                }
            }
            Err(error) => self.fail_and_exit(event_loop, format!("renderer init failed: {error}")),
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        if self.exit_requested {
            return;
        }
        self.input.handle_window_event(&event);
        if let Some(replay_input) = &mut self.replay_input {
            replay_input.handle_window_event(&event);
        }
        match event {
            WindowEvent::CloseRequested => self.exit_cleanly(event_loop),
            WindowEvent::Resized(size) => {
                let Some(renderer) = self.renderer.as_mut() else {
                    return;
                };
                if let Err(error) = renderer.resize(size) {
                    self.fail_and_exit(event_loop, format!("resize failed: {error}"));
                }
            }
            WindowEvent::RedrawRequested if self.window_visible => {
                self.draw_frame(event_loop);
            }
            WindowEvent::RedrawRequested => {}
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.failed || self.exit_requested {
            return;
        }
        // Surface async writer failures loudly even on frames we do not draw.
        if let Some(writer) = &self.state_writer
            && let Some(error) = writer.take_error()
        {
            self.fail_and_exit(event_loop, error.to_string());
            return;
        }
        if self.renderer.is_none() {
            return;
        }
        let now = Instant::now();
        if now >= self.next_frame_at {
            if self.window_visible {
                if let Some(renderer) = &self.renderer {
                    renderer.request_redraw();
                }
            } else if !self.draw_frame(event_loop) {
                return;
            }
            let interval = self.frame_interval(now);
            self.next_frame_at = now + interval;
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_frame_at));
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if self.runtime.lifecycle_report().started {
            self.shutdown_runtime();
        }
        let status = if self.failed { "failed" } else { "exited" };
        // #1464: this is the authoritative terminal-state persist. `exiting()`
        // is a winit trait method returning `()`, so we cannot propagate — but a
        // swallowed error leaves the on-disk runtime state stale (e.g. still
        // "running") while the process claims a clean exit. Surface it loudly so
        // the failure is observable via the log artifact.
        if let Err(error) = self.write_state(status, self.failure_reason.clone()) {
            self.failed = true;
            tracing::error!(
                code = "RUNTIME_HOST_TERMINAL_STATE_WRITE_FAILED",
                status,
                %error,
                "failed to persist terminal runtime state on exit; on-disk state is stale"
            );
        }
        // Flush and stop the writer thread; the final transition above already
        // persisted the terminal state synchronously.
        if let Err(error) = self.shutdown_state_writer() {
            tracing::error!(
                code = "RUNTIME_HOST_STATE_WRITER_SHUTDOWN_FAILED",
                %error,
                "failed to flush/stop the runtime state writer on exit"
            );
        }
    }
}
