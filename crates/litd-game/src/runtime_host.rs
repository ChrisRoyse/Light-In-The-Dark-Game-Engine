use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use litd_engine::{
    EngineError,
    app::{AppFrameStats, AppModule, AppRuntime},
    game_package::RuntimePackageReadback,
    input::{ACTION_CAMERA_FORWARD, ACTION_CONFIRM, InputState},
    performance_quality::GraphicsQualitySettings,
    render::{FrameStats, RendererInfo, editor_world::EditorWorldRenderEvidence},
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId},
};

use crate::{
    runtime_audio::GameRuntimeAudio,
    runtime_renderer::GameRuntimeRenderer,
    runtime_state::{
        RuntimeCounterState, RuntimeHostState, RuntimeHostStateParts, RuntimeHostStateReadback,
        RuntimeInputSnapshot, build_runtime_host_state, normalize_state_path,
        write_runtime_state_with_readback,
    },
};

const WINDOW_PREFIX: &str = "Light in the Dark Runtime";
const DEFAULT_WIDTH: f64 = 1280.0;
const DEFAULT_HEIGHT: f64 = 720.0;
const MIN_WIDTH: f64 = 640.0;
const MIN_HEIGHT: f64 = 360.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeHostConfig {
    pub runtime_state_path: Option<PathBuf>,
    pub max_frames: Option<u64>,
    pub quality: Option<GraphicsQualitySettings>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeHostFinalReport {
    pub final_state: RuntimeHostState,
    pub state_readback: Option<RuntimeHostStateReadback>,
}

pub fn run_runtime_host(
    package: RuntimePackageReadback,
    config: RuntimeHostConfig,
) -> Result<RuntimeHostFinalReport, EngineError> {
    if matches!(config.max_frames, Some(0)) {
        return Err(runtime_host_error(
            "max_frames",
            "--max-frames must be greater than zero",
        ));
    }
    let event_loop = EventLoop::new()
        .map_err(|error| runtime_host_error("event_loop.create", error.to_string()))?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = RuntimeHostApp::new(package, config)?;
    app.write_state("accepted", None)?;
    event_loop
        .run_app(&mut app)
        .map_err(|error| runtime_host_error("event_loop.run", error.to_string()))?;
    if app.failed {
        return Err(runtime_host_error(
            "event_loop.failed",
            app.failure_reason
                .unwrap_or_else(|| "runtime host failed without a recorded reason".to_string()),
        ));
    }
    app.final_report()
}

struct RuntimeHostApp {
    package: RuntimePackageReadback,
    runtime_state_path: Option<PathBuf>,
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
    last_world: Option<EditorWorldRenderEvidence>,
    last_state: Option<RuntimeHostState>,
    last_state_readback: Option<RuntimeHostStateReadback>,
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
        runtime
            .modules_mut()
            .register(GameRuntimeModule::new(Arc::clone(&counters)))?;
        let audio = GameRuntimeAudio::from_package(&package)?;
        let runtime_state_path = config
            .runtime_state_path
            .map(normalize_state_path)
            .transpose()?;
        if let Some(quality) = config.quality {
            quality.validate()?;
        }
        Ok(Self {
            package,
            runtime_state_path,
            max_frames: config.max_frames,
            runtime,
            input: InputState::with_editor_defaults(),
            counters,
            renderer: None,
            audio,
            quality: config.quality,
            last_app_frame: None,
            last_render_frame: None,
            last_renderer_info: None,
            last_world: None,
            last_state: None,
            last_state_readback: None,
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
        self.shutdown_runtime();
        if let Err(error) = self.write_state("closed", None) {
            self.failed = true;
            self.failure_reason = Some(error.to_string());
        }
        event_loop.exit();
    }

    fn fail_and_exit(&mut self, event_loop: &ActiveEventLoop, reason: String) {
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

    fn write_state(
        &mut self,
        status: &'static str,
        last_error: Option<String>,
    ) -> Result<(), EngineError> {
        let input = RuntimeInputSnapshot {
            stats: self.input.stats(),
            camera_forward_down: self.input.action_state(ACTION_CAMERA_FORWARD).down,
            confirm_down: self.input.action_state(ACTION_CONFIRM).down,
        };
        let camera = self.renderer.as_ref().map(GameRuntimeRenderer::camera);
        let state = build_runtime_host_state(RuntimeHostStateParts {
            status,
            package: &self.package,
            counters: self.counters.snapshot(),
            input,
            app_frame: self.last_app_frame.as_ref(),
            render_frame: self.last_render_frame.as_ref(),
            renderer: self.last_renderer_info.as_ref(),
            world: self.last_world.as_ref(),
            audio: Some(self.audio.state()),
            camera,
            quality: self.quality,
            last_error,
        });
        if let Some(path) = &self.runtime_state_path {
            let readback = write_runtime_state_with_readback(path, &state)?;
            self.last_state_readback = Some(readback);
        }
        self.last_state = Some(state);
        Ok(())
    }

    fn final_report(self) -> Result<RuntimeHostFinalReport, EngineError> {
        let final_state = self.last_state.ok_or_else(|| {
            runtime_host_error(
                "state.final",
                "runtime host exited without writing any runtime state",
            )
        })?;
        Ok(RuntimeHostFinalReport {
            final_state,
            state_readback: self.last_state_readback,
        })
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
        )) {
            Ok(renderer) => {
                self.last_renderer_info = Some(renderer.info());
                if !self.start_runtime(event_loop) {
                    return;
                }
                visible_window.set_visible(true);
                renderer.request_redraw();
                self.renderer = Some(renderer);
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
        self.input.handle_window_event(&event);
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
            WindowEvent::RedrawRequested => {
                let app_frame = match self.runtime.frame(Instant::now()) {
                    Ok(stats) => stats,
                    Err(error) => {
                        self.fail_and_exit(event_loop, format!("runtime frame failed: {error}"));
                        return;
                    }
                };
                let Some(renderer) = self.renderer.as_mut() else {
                    self.fail_and_exit(event_loop, "renderer missing during redraw".to_string());
                    return;
                };
                let (render_frame, renderer_info, world) = match renderer.render_frame(&self.input)
                {
                    Ok(frame) => frame,
                    Err(error) => {
                        self.fail_and_exit(event_loop, format!("render frame failed: {error}"));
                        return;
                    }
                };
                self.last_app_frame = Some(app_frame);
                self.last_render_frame = Some(render_frame);
                self.last_renderer_info = Some(renderer_info);
                self.last_world = Some(world);
                if let Err(error) = self.write_state("running", None) {
                    self.fail_and_exit(event_loop, error.to_string());
                    return;
                }
                if self
                    .max_frames
                    .is_some_and(|max_frames| app_frame.frame_index >= max_frames)
                {
                    self.exit_cleanly(event_loop);
                    return;
                }
                self.input.finish_frame();
                if let Some(renderer) = &self.renderer {
                    renderer.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(renderer) = &self.renderer {
            std::thread::sleep(
                self.runtime
                    .sleep_hint(Instant::now())
                    .min(GameRuntimeRenderer::frame_duration_hint()),
            );
            renderer.request_redraw();
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if self.runtime.lifecycle_report().started {
            self.shutdown_runtime();
        }
        let status = if self.failed { "failed" } else { "exited" };
        let _ = self.write_state(status, self.failure_reason.clone());
    }
}

#[derive(Default)]
struct RuntimeCounters {
    starts: AtomicU64,
    fixed_ticks: AtomicU64,
    updates: AtomicU64,
    shutdowns: AtomicU64,
}

impl RuntimeCounters {
    fn snapshot(&self) -> RuntimeCounterState {
        RuntimeCounterState {
            runtime_start_calls: self.starts.load(Ordering::Relaxed),
            fixed_tick_total: self.fixed_ticks.load(Ordering::Relaxed),
            update_total: self.updates.load(Ordering::Relaxed),
            runtime_shutdown_calls: self.shutdowns.load(Ordering::Relaxed),
        }
    }
}

struct GameRuntimeModule {
    counters: Arc<RuntimeCounters>,
}

impl GameRuntimeModule {
    fn new(counters: Arc<RuntimeCounters>) -> Self {
        Self { counters }
    }
}

impl AppModule for GameRuntimeModule {
    fn name(&self) -> &'static str {
        "game.runtime"
    }

    fn on_start(&mut self) -> Result<(), EngineError> {
        self.counters.starts.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn on_fixed_update(&mut self, _tick: &litd_engine::app::FrameTick) -> Result<(), EngineError> {
        self.counters.fixed_ticks.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn on_update(&mut self, _tick: &litd_engine::app::FrameTick) -> Result<(), EngineError> {
        self.counters.updates.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn on_shutdown(&mut self) -> Result<(), EngineError> {
        self.counters.shutdowns.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

fn runtime_host_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    let field = format!("litd_game.runtime.{}", field.into());
    let reason = reason.into();
    tracing::error!(
        field = %field,
        reason = %reason,
        code = "LITD-GAME-RUNTIME-HOST",
        "litd-game runtime host failed"
    );
    EngineError::GamePackageInvalidConfig { field, reason }
}
