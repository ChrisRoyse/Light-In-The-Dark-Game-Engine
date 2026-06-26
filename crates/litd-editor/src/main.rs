//! `litd-editor` — the Light in the Dark editor entry point.
//!
//! This first renderer milestone opens the real editor window and presents a
//! wgpu clear frame so FSV can verify the running surface directly.

mod fail_loud;

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    time::Instant,
};

use litd_engine::{
    EngineError,
    app::{AppFrameStats, AppModule, AppRuntime, LifecycleReport},
    diagnostics::log_engine_error,
    input::{ACTION_CAMERA_FORWARD, ACTION_CONFIRM, InputState, InputStats},
    render::{ClearRenderer, FrameStats, RendererInfo},
};
use tracing::{error, info, warn};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId},
};

const WINDOW_TITLE: &str = "Light in the Dark Editor - engine app loop FSV";
const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.03,
    g: 0.07,
    b: 0.12,
    a: 1.0,
};

struct EditorApp {
    renderer: Option<ClearRenderer>,
    runtime: AppRuntime,
    input: InputState,
    fsv: FsvConfig,
}

#[derive(Default)]
struct FsvConfig {
    target_frames: Option<u64>,
    stats_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy)]
struct InputFsvSnapshot {
    stats: InputStats,
    camera_forward_down: bool,
    confirm_down: bool,
}

struct EditorFsvSnapshot<'a> {
    info: &'a RendererInfo,
    render_stats: &'a FrameStats,
    app_stats: &'a AppFrameStats,
    input: InputFsvSnapshot,
}

impl FsvConfig {
    fn from_env() -> Self {
        let target_frames =
            env::var("LITD_FSV_FRAMES")
                .ok()
                .and_then(|value| match value.parse::<u64>() {
                    Ok(frames) => Some(frames),
                    Err(err) => {
                        warn!(value, error = %err, "ignoring invalid LITD_FSV_FRAMES");
                        None
                    }
                });
        let stats_path = env::var("LITD_FSV_STATS").ok().map(PathBuf::from);
        Self {
            target_frames,
            stats_path,
        }
    }
}

impl EditorApp {
    fn new() -> Result<Self, EngineError> {
        let mut runtime = AppRuntime::default();
        runtime.modules_mut().register(EditorRuntimeModule)?;
        Ok(Self {
            renderer: None,
            runtime,
            input: InputState::with_editor_defaults(),
            fsv: FsvConfig::from_env(),
        })
    }

    fn start_runtime(&mut self, event_loop: &ActiveEventLoop) -> bool {
        match self.runtime.start() {
            Ok(report) => {
                info!(
                    module_count = report.module_count,
                    module_start_calls = report.module_start_calls,
                    started = report.started,
                    "app runtime started"
                );
                true
            }
            Err(err) => {
                log_engine_error("editor_app_runtime_start", &err);
                event_loop.exit();
                false
            }
        }
    }

    fn shutdown_runtime(&mut self) -> LifecycleReport {
        match self.runtime.shutdown() {
            Ok(report) => {
                info!(
                    module_count = report.module_count,
                    clean_shutdown = report.clean_shutdown,
                    module_shutdown_calls = report.module_shutdown_calls,
                    "app runtime stopped"
                );
                report
            }
            Err(err) => {
                log_engine_error("editor_app_runtime_shutdown", &err);
                self.runtime.lifecycle_report()
            }
        }
    }

    fn exit_cleanly(&mut self, event_loop: &ActiveEventLoop) {
        self.shutdown_runtime();
        event_loop.exit();
    }

    fn handle_fsv_exit(
        &mut self,
        event_loop: &ActiveEventLoop,
        snapshot: EditorFsvSnapshot<'_>,
    ) -> bool {
        let Some(target_frames) = self.fsv.target_frames else {
            return false;
        };
        if snapshot.render_stats.frame_index < target_frames {
            return false;
        }

        let lifecycle = self.shutdown_runtime();
        if let Some(path) = &self.fsv.stats_path {
            match write_fsv_stats(path, WINDOW_TITLE, &snapshot, &lifecycle) {
                Ok(()) => info!(path = %path.display(), "wrote app/runtime FSV stats"),
                Err(err) => {
                    error!(path = %path.display(), error = %err, "failed to write app/runtime FSV stats")
                }
            }
        }
        event_loop.exit();
        true
    }
}

struct EditorRuntimeModule;

impl AppModule for EditorRuntimeModule {
    fn name(&self) -> &'static str {
        "editor.runtime"
    }
}

impl ApplicationHandler for EditorApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.renderer.is_some() {
            return;
        }

        let attrs = Window::default_attributes()
            .with_title(WINDOW_TITLE)
            .with_inner_size(LogicalSize::new(1280.0, 720.0))
            .with_min_inner_size(LogicalSize::new(640.0, 360.0));
        let window = match event_loop.create_window(attrs) {
            Ok(window) => Arc::new(window),
            Err(err) => {
                error!(error = %err, "failed to create editor window");
                event_loop.exit();
                return;
            }
        };

        match pollster::block_on(ClearRenderer::new(window, CLEAR_COLOR)) {
            Ok(renderer) => {
                let info = renderer.info();
                info!(
                    adapter = %info.adapter.name,
                    backend = %info.adapter.backend,
                    device_type = %info.adapter.device_type,
                    surface_format = %info.surface_format,
                    present_mode = %info.present_mode,
                    width = info.width,
                    height = info.height,
                    render_graph_passes = info.render_graph_passes,
                    clear_color = ?info.clear_color,
                    max_draw_calls = info.budget.max_draw_calls,
                    max_allocations = info.budget.max_allocations,
                    "renderer initialized"
                );
                if !self.start_runtime(event_loop) {
                    return;
                }
                renderer.request_redraw();
                self.renderer = Some(renderer);
            }
            Err(err) => {
                log_engine_error("editor_renderer_init", &err);
                event_loop.exit();
            }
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
                if let Err(err) = renderer.resize(size) {
                    warn!(error = %err, width = size.width, height = size.height, "resize ignored");
                }
            }
            WindowEvent::RedrawRequested => {
                let app_stats = match self.runtime.frame(Instant::now()) {
                    Ok(stats) => stats,
                    Err(err) => {
                        log_engine_error("editor_app_frame", &err);
                        self.exit_cleanly(event_loop);
                        return;
                    }
                };
                let (stats, renderer_info) = {
                    let Some(renderer) = self.renderer.as_mut() else {
                        return;
                    };
                    match renderer.render_clear_frame() {
                        Ok(stats) => {
                            info!(
                                app_frame = app_stats.frame_index,
                                variable_delta_ns = app_stats.variable_delta_ns,
                                fixed_delta_ns = app_stats.fixed_delta_ns,
                                fixed_steps = app_stats.fixed_steps,
                                dropped_fixed_steps = app_stats.dropped_fixed_steps,
                                module_fixed_updates = app_stats.module_fixed_updates,
                                module_updates = app_stats.module_updates,
                                sleep_hint_ns = app_stats.sleep_hint_ns,
                                "app frame stepped"
                            );
                            info!(
                                frame = stats.frame_index,
                                width = stats.width,
                                height = stats.height,
                                frame_ns = stats.frame_ns,
                                render_graph_passes = stats.render_graph_passes,
                                draw_calls = stats.draw_calls,
                                allocations = stats.allocations,
                                budget_ok = stats.budget_ok,
                                clear_color = ?stats.clear_color,
                                "presented clear frame"
                            );
                            let renderer_info = renderer.info();
                            (stats, renderer_info)
                        }
                        Err(err) => {
                            log_engine_error("editor_render_frame", &err);
                            self.exit_cleanly(event_loop);
                            return;
                        }
                    }
                };
                let input_stats = self.input.stats();
                let input = InputFsvSnapshot {
                    stats: input_stats,
                    camera_forward_down: self.input.action_state(ACTION_CAMERA_FORWARD).down,
                    confirm_down: self.input.action_state(ACTION_CONFIRM).down,
                };
                if self.handle_fsv_exit(
                    event_loop,
                    EditorFsvSnapshot {
                        info: &renderer_info,
                        render_stats: &stats,
                        app_stats: &app_stats,
                        input,
                    },
                ) {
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
            std::thread::sleep(self.runtime.sleep_hint(Instant::now()));
            renderer.request_redraw();
        }
    }
}

fn main() -> ExitCode {
    litd_engine::init_logging();
    info!(
        version = litd_engine::VERSION,
        "Light in the Dark editor starting"
    );
    if let Some(exit_code) = fail_loud::run_from_env() {
        return exit_code;
    }

    let event_loop = match EventLoop::new() {
        Ok(event_loop) => event_loop,
        Err(err) => {
            error!(error = %err, "failed to create winit event loop");
            return ExitCode::FAILURE;
        }
    };
    event_loop.set_control_flow(ControlFlow::Poll);

    let mut app = match EditorApp::new() {
        Ok(app) => app,
        Err(err) => {
            log_engine_error("editor_app_init", &err);
            return ExitCode::FAILURE;
        }
    };
    match event_loop.run_app(&mut app) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            error!(error = %err, "editor event loop failed");
            ExitCode::FAILURE
        }
    }
}

fn write_fsv_stats(
    path: &Path,
    window_title: &str,
    snapshot: &EditorFsvSnapshot<'_>,
    lifecycle: &LifecycleReport,
) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        path,
        format!(
            "window_title={window_title}\n\
             adapter={}\n\
             backend={}\n\
             device_type={}\n\
             surface_format={}\n\
             present_mode={}\n\
             width={}\n\
             height={}\n\
             frames_presented={}\n\
             render_graph_passes={}\n\
             draw_calls={}\n\
             allocations={}\n\
             budget_max_draw_calls={}\n\
             budget_max_allocations={}\n\
             budget_ok={}\n\
             clear_color={:?}\n\
             app_frame_index={}\n\
             app_variable_delta_ns={}\n\
             app_fixed_delta_ns={}\n\
             app_fixed_steps={}\n\
             app_dropped_fixed_steps={}\n\
             app_accumulated_time_ns={}\n\
             app_target_frame_ns={}\n\
             app_sleep_hint_ns={}\n\
             frame_module_fixed_updates={}\n\
             frame_module_updates={}\n\
             input_frame_index={}\n\
             input_action_count={}\n\
             input_binding_count={}\n\
             input_active_binding_count={}\n\
             input_events_seen={}\n\
             input_cursor_x={}\n\
             input_cursor_y={}\n\
             input_camera_forward_down={}\n\
             input_confirm_down={}\n\
             module_count={}\n\
             module_started={}\n\
             module_clean_shutdown={}\n\
             module_start_calls={}\n\
             module_fixed_update_calls={}\n\
             module_update_calls={}\n\
             module_shutdown_calls={}\n",
            snapshot.info.adapter.name,
            snapshot.info.adapter.backend,
            snapshot.info.adapter.device_type,
            snapshot.info.surface_format,
            snapshot.info.present_mode,
            snapshot.render_stats.width,
            snapshot.render_stats.height,
            snapshot.render_stats.frame_index,
            snapshot.render_stats.render_graph_passes,
            snapshot.render_stats.draw_calls,
            snapshot.render_stats.allocations,
            snapshot.render_stats.budget.max_draw_calls,
            snapshot.render_stats.budget.max_allocations,
            snapshot.render_stats.budget_ok,
            snapshot.render_stats.clear_color,
            snapshot.app_stats.frame_index,
            snapshot.app_stats.variable_delta_ns,
            snapshot.app_stats.fixed_delta_ns,
            snapshot.app_stats.fixed_steps,
            snapshot.app_stats.dropped_fixed_steps,
            snapshot.app_stats.accumulated_time_ns,
            snapshot.app_stats.target_frame_ns,
            snapshot.app_stats.sleep_hint_ns,
            snapshot.app_stats.module_fixed_updates,
            snapshot.app_stats.module_updates,
            snapshot.input.stats.frame_index,
            snapshot.input.stats.action_count,
            snapshot.input.stats.binding_count,
            snapshot.input.stats.active_binding_count,
            snapshot.input.stats.events_seen,
            snapshot
                .input
                .stats
                .cursor_position
                .map(|position| format!("{:.1}", position.0))
                .unwrap_or_default(),
            snapshot
                .input
                .stats
                .cursor_position
                .map(|position| format!("{:.1}", position.1))
                .unwrap_or_default(),
            snapshot.input.camera_forward_down,
            snapshot.input.confirm_down,
            lifecycle.module_count,
            lifecycle.started,
            lifecycle.clean_shutdown,
            lifecycle.module_start_calls,
            lifecycle.module_fixed_update_calls,
            lifecycle.module_update_calls,
            lifecycle.module_shutdown_calls,
        ),
    )
}
