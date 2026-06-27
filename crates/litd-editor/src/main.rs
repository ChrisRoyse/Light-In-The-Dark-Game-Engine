//! `litd-editor` — the Light in the Dark editor entry point.
//!
//! This first renderer milestone opens the real editor window and presents a
//! wgpu clear frame so FSV can verify the running surface directly.

mod fail_loud;
mod main_fsv;
mod main_shell_overlay;

use std::{env, path::PathBuf, process::ExitCode, sync::Arc, time::Instant};

use litd_engine::{
    EngineError,
    app::{AppModule, AppRuntime, LifecycleReport},
    diagnostics::log_engine_error,
    input::{ACTION_CAMERA_FORWARD, ACTION_CONFIRM, InputState},
    render::ClearRenderer,
};
use main_fsv::{EditorFsvSnapshot, InputFsvSnapshot, write_fsv_stats};
use main_shell_overlay::EditorShellRuntime;
use tracing::{error, info, warn};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, MouseButton, WindowEvent},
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
    shell: Option<EditorShellRuntime>,
    runtime: AppRuntime,
    input: InputState,
    fsv: FsvConfig,
}

#[derive(Default)]
struct FsvConfig {
    target_frames: Option<u64>,
    stats_path: Option<PathBuf>,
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
            shell: None,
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
                let shell = match EditorShellRuntime::new(info.width, info.height) {
                    Ok(shell) => shell,
                    Err(err) => {
                        log_engine_error("editor_shell_runtime_init", &err);
                        event_loop.exit();
                        return;
                    }
                };
                let shell_evidence = shell.evidence();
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
                    shell_overlay_rect_count = shell_evidence.overlay_rect_count,
                    shell_active_mode = ?shell_evidence.active_mode,
                    shell_active_inspector = %shell_evidence.active_inspector_title,
                    "renderer initialized"
                );
                if !self.start_runtime(event_loop) {
                    return;
                }
                renderer.request_redraw();
                self.renderer = Some(renderer);
                self.shell = Some(shell);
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
                    return;
                }
                let Some(shell) = self.shell.as_mut() else {
                    log_engine_error(
                        "editor_shell_runtime_resize",
                        &EngineError::UiRenderInvalidConfig {
                            field: "editor.shell.runtime".to_string(),
                            reason: "shell runtime missing during resize".to_string(),
                        },
                    );
                    self.exit_cleanly(event_loop);
                    return;
                };
                if let Err(err) = shell.rebuild_for_size(size.width, size.height) {
                    log_engine_error("editor_shell_runtime_resize", &err);
                    self.exit_cleanly(event_loop);
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                let Some(cursor) = self.input.stats().cursor_position else {
                    warn!("left click ignored because cursor position is unknown");
                    return;
                };
                let Some(shell) = self.shell.as_mut() else {
                    log_engine_error(
                        "editor_shell_runtime_click",
                        &EngineError::UiRenderInvalidConfig {
                            field: "editor.shell.runtime".to_string(),
                            reason: "shell runtime missing during click".to_string(),
                        },
                    );
                    self.exit_cleanly(event_loop);
                    return;
                };
                match shell.handle_click(cursor) {
                    Ok(Some(mode)) => {
                        info!(mode = ?mode, "editor mode tab selected");
                        if let Some(renderer) = &self.renderer {
                            renderer.request_redraw();
                        }
                    }
                    Ok(None) => {}
                    Err(err) => {
                        log_engine_error("editor_shell_runtime_click", &err);
                        self.exit_cleanly(event_loop);
                    }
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
                    let Some(shell) = self.shell.as_ref() else {
                        log_engine_error(
                            "editor_shell_runtime_redraw",
                            &EngineError::UiRenderInvalidConfig {
                                field: "editor.shell.runtime".to_string(),
                                reason: "shell runtime missing during redraw".to_string(),
                            },
                        );
                        self.exit_cleanly(event_loop);
                        return;
                    };
                    let Some(renderer) = self.renderer.as_mut() else {
                        return;
                    };
                    match renderer.render_overlay_frame(&shell.frame().overlay_rects) {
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
                                shell_overlay_rect_count = shell.frame().overlay_rects.len(),
                                shell_active_mode = ?shell.frame().active_mode,
                                "presented editor shell frame"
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
                let Some(shell) = self.shell.as_ref() else {
                    log_engine_error(
                        "editor_shell_runtime_fsv",
                        &EngineError::UiRenderInvalidConfig {
                            field: "editor.shell.runtime".to_string(),
                            reason: "shell runtime missing during FSV snapshot".to_string(),
                        },
                    );
                    self.exit_cleanly(event_loop);
                    return;
                };
                if self.handle_fsv_exit(
                    event_loop,
                    EditorFsvSnapshot {
                        info: &renderer_info,
                        render_stats: &stats,
                        app_stats: &app_stats,
                        input,
                        shell: shell.evidence(),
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
