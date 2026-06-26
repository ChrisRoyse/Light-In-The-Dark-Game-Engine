//! `litd-editor` — the Light in the Dark editor entry point.
//!
//! This first renderer milestone opens the real editor window and presents a
//! wgpu clear frame so FSV can verify the running surface directly.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
};

use litd_engine::render::{ClearRenderer, FrameStats, RendererInfo};
use tracing::{error, info, warn};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId},
};

const WINDOW_TITLE: &str = "Light in the Dark Editor - wgpu surface FSV";
const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.03,
    g: 0.07,
    b: 0.12,
    a: 1.0,
};

#[derive(Default)]
struct EditorApp {
    renderer: Option<ClearRenderer>,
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
    fn new() -> Self {
        Self {
            renderer: None,
            fsv: FsvConfig::from_env(),
        }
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
                renderer.request_redraw();
                self.renderer = Some(renderer);
            }
            Err(err) => {
                error!(error = %err, "failed to initialize renderer");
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
        let target_frames = self.fsv.target_frames;
        let stats_path = self.fsv.stats_path.clone();
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Err(err) = renderer.resize(size) {
                    warn!(error = %err, width = size.width, height = size.height, "resize ignored");
                }
            }
            WindowEvent::RedrawRequested => match renderer.render_clear_frame() {
                Ok(stats) => {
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
                    let info = renderer.info();
                    if maybe_finish_fsv(
                        event_loop,
                        target_frames,
                        stats_path.as_deref(),
                        &stats,
                        &info,
                    ) {
                        return;
                    }
                    renderer.request_redraw();
                }
                Err(err) => {
                    error!(error = %err, "render frame failed");
                    event_loop.exit();
                }
            },
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(renderer) = &self.renderer {
            std::thread::sleep(ClearRenderer::frame_duration_hint());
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

    let event_loop = match EventLoop::new() {
        Ok(event_loop) => event_loop,
        Err(err) => {
            error!(error = %err, "failed to create winit event loop");
            return ExitCode::FAILURE;
        }
    };
    event_loop.set_control_flow(ControlFlow::Poll);

    let mut app = EditorApp::new();
    match event_loop.run_app(&mut app) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            error!(error = %err, "editor event loop failed");
            ExitCode::FAILURE
        }
    }
}

fn maybe_finish_fsv(
    event_loop: &ActiveEventLoop,
    target_frames: Option<u64>,
    stats_path: Option<&Path>,
    stats: &FrameStats,
    info: &RendererInfo,
) -> bool {
    let Some(target_frames) = target_frames else {
        return false;
    };
    if stats.frame_index < target_frames {
        return false;
    }

    if let Some(path) = stats_path {
        match write_fsv_stats(path, WINDOW_TITLE, info, stats) {
            Ok(()) => info!(path = %path.display(), "wrote renderer FSV stats"),
            Err(err) => {
                error!(path = %path.display(), error = %err, "failed to write renderer FSV stats")
            }
        }
    }
    event_loop.exit();
    true
}

fn write_fsv_stats(
    path: &Path,
    window_title: &str,
    info: &RendererInfo,
    stats: &FrameStats,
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
             clear_color={:?}\n",
            info.adapter.name,
            info.adapter.backend,
            info.adapter.device_type,
            info.surface_format,
            info.present_mode,
            stats.width,
            stats.height,
            stats.frame_index,
            stats.render_graph_passes,
            stats.draw_calls,
            stats.allocations,
            stats.budget.max_draw_calls,
            stats.budget.max_allocations,
            stats.budget_ok,
            stats.clear_color,
        ),
    )
}
