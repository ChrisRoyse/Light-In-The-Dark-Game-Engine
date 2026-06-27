//! First renderer slice: create/configure a wgpu surface, clear it, and present
//! frames with source-of-truth stats for FSV readback.

pub mod batching;
pub mod camera;
pub mod lighting;
pub mod material;
mod overlay;
pub mod post;
pub mod reference;
pub mod screen_space;
pub mod shader;
pub mod shadow;
pub mod stylized;
pub mod ui;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use winit::{dpi::PhysicalSize, window::Window};

use crate::{EngineError, gpu::AdapterReport};

pub use overlay::OverlayRect;

#[derive(Debug, Clone, Copy)]
pub struct FrameBudget {
    pub max_draw_calls: u32,
    pub max_allocations: u32,
}

impl Default for FrameBudget {
    fn default() -> Self {
        Self {
            max_draw_calls: 300,
            max_allocations: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FrameStats {
    pub frame_index: u64,
    pub width: u32,
    pub height: u32,
    pub render_graph_passes: u32,
    pub draw_calls: u32,
    pub allocations: u32,
    pub frame_ns: u128,
    pub clear_color: [f64; 4],
    pub budget: FrameBudget,
    pub budget_ok: bool,
}

#[derive(Debug, Clone)]
pub struct RendererInfo {
    pub adapter: AdapterReport,
    pub surface_format: String,
    pub present_mode: String,
    pub width: u32,
    pub height: u32,
    pub render_graph_passes: u32,
    pub clear_color: [f64; 4],
    pub budget: FrameBudget,
}

#[derive(Debug, Clone)]
pub struct RenderGraph {
    passes: Vec<RenderPassNode>,
}

impl RenderGraph {
    pub fn clear_only(color: wgpu::Color) -> Self {
        Self {
            passes: vec![RenderPassNode {
                label: "litd-clear-frame",
                kind: RenderPassKind::Clear {
                    color: color_array(color),
                },
            }],
        }
    }

    pub fn pass_count(&self) -> usize {
        self.passes.len()
    }

    fn clear_pass(&self) -> (&'static str, wgpu::Color) {
        let pass = self
            .passes
            .first()
            .expect("ClearRenderer owns a clear-only render graph");
        match pass.kind {
            RenderPassKind::Clear { color } => (pass.label, color_from_array(color)),
        }
    }
}

#[derive(Debug, Clone)]
pub struct RenderPassNode {
    pub label: &'static str,
    pub kind: RenderPassKind,
}

#[derive(Debug, Clone, Copy)]
pub enum RenderPassKind {
    Clear { color: [f64; 4] },
}

pub struct ClearRenderer {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    adapter: AdapterReport,
    render_graph: RenderGraph,
    overlay: overlay::OverlayResources,
    budget: FrameBudget,
    frame_index: u64,
}

impl ClearRenderer {
    pub async fn new(window: Arc<Window>, clear_color: wgpu::Color) -> Result<Self, EngineError> {
        let size = non_zero_size(window.inner_size())?;
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let surface = instance.create_surface(window.clone())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: Some(&surface),
            })
            .await
            .ok_or(EngineError::NoSurfaceAdapter)?;

        let adapter_info = adapter_report(&adapter.get_info());
        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("litd-render-device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                    memory_hints: wgpu::MemoryHints::Performance,
                },
                None,
            )
            .await?;

        let config = surface
            .get_default_config(&adapter, size.width, size.height)
            .ok_or(EngineError::NoSurfaceConfig {
                width: size.width,
                height: size.height,
            })?;
        surface.configure(&device, &config);

        let overlay = overlay::OverlayResources::new(&device, config.format);

        Ok(Self {
            window,
            surface,
            device,
            queue,
            config,
            adapter: adapter_info,
            render_graph: RenderGraph::clear_only(clear_color),
            overlay,
            budget: FrameBudget::default(),
            frame_index: 0,
        })
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    pub fn info(&self) -> RendererInfo {
        RendererInfo {
            adapter: self.adapter.clone(),
            surface_format: format!("{:?}", self.config.format),
            present_mode: format!("{:?}", self.config.present_mode),
            width: self.config.width,
            height: self.config.height,
            render_graph_passes: self.render_graph.pass_count() as u32,
            clear_color: color_array(self.render_graph.clear_pass().1),
            budget: self.budget,
        }
    }

    pub fn resize(&mut self, size: PhysicalSize<u32>) -> Result<(), EngineError> {
        let size = non_zero_size(size)?;
        if self.config.width == size.width && self.config.height == size.height {
            return Ok(());
        }
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(&self.device, &self.config);
        Ok(())
    }

    pub fn render_clear_frame(&mut self) -> Result<FrameStats, EngineError> {
        self.render_overlay_frame(&[])
    }

    pub fn render_overlay_frame(
        &mut self,
        overlay_rects: &[OverlayRect],
    ) -> Result<FrameStats, EngineError> {
        let started = Instant::now();
        let surface_texture = match self.surface.get_current_texture() {
            Ok(texture) => texture,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.device, &self.config);
                self.surface.get_current_texture()?
            }
            Err(err) => return Err(err.into()),
        };
        let view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("litd-clear-frame-encoder"),
            });
        let (pass_label, clear_color) = self.render_graph.clear_pass();
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(pass_label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            self.overlay.draw(
                &self.queue,
                &mut pass,
                self.config.width,
                self.config.height,
                overlay_rects,
            )?;
        }
        self.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        surface_texture.present();

        self.frame_index += 1;
        let frame_ns = started.elapsed().as_nanos();
        let draw_calls = u32::from(!overlay_rects.is_empty());
        let allocations = 0;
        Ok(FrameStats {
            frame_index: self.frame_index,
            width: self.config.width,
            height: self.config.height,
            render_graph_passes: self.render_graph.pass_count() as u32,
            draw_calls,
            allocations,
            frame_ns,
            clear_color: color_array(clear_color),
            budget: self.budget,
            budget_ok: draw_calls <= self.budget.max_draw_calls
                && allocations <= self.budget.max_allocations,
        })
    }

    pub fn request_redraw(&self) {
        self.window.request_redraw();
    }

    pub fn frame_duration_hint() -> Duration {
        Duration::from_millis(16)
    }
}

fn non_zero_size(size: PhysicalSize<u32>) -> Result<PhysicalSize<u32>, EngineError> {
    if size.width == 0 || size.height == 0 {
        return Err(EngineError::InvalidSurfaceSize {
            width: size.width,
            height: size.height,
        });
    }
    Ok(size)
}

fn adapter_report(info: &wgpu::AdapterInfo) -> AdapterReport {
    AdapterReport {
        name: info.name.clone(),
        backend: format!("{:?}", info.backend),
        device_type: format!("{:?}", info.device_type),
        driver: info.driver.clone(),
        driver_info: info.driver_info.clone(),
    }
}

fn color_array(color: wgpu::Color) -> [f64; 4] {
    [color.r, color.g, color.b, color.a]
}

fn color_from_array(color: [f64; 4]) -> wgpu::Color {
    wgpu::Color {
        r: color[0],
        g: color[1],
        b: color[2],
        a: color[3],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_width_size_fails_loud() {
        match non_zero_size(PhysicalSize::new(0, 720)) {
            Err(EngineError::InvalidSurfaceSize { width, height }) => {
                assert_eq!(width, 0);
                assert_eq!(height, 720);
            }
            other => panic!("expected InvalidSurfaceSize, got {other:?}"),
        }
    }

    #[test]
    fn zero_height_size_fails_loud() {
        match non_zero_size(PhysicalSize::new(1280, 0)) {
            Err(EngineError::InvalidSurfaceSize { width, height }) => {
                assert_eq!(width, 1280);
                assert_eq!(height, 0);
            }
            other => panic!("expected InvalidSurfaceSize, got {other:?}"),
        }
    }

    #[test]
    fn default_budget_allows_empty_clear_pass_stats() {
        let budget = FrameBudget::default();
        assert_eq!(budget.max_draw_calls, 300);
        assert_eq!(budget.max_allocations, 0);
    }

    #[test]
    fn clear_graph_reports_one_pass_and_color() {
        let graph = RenderGraph::clear_only(wgpu::Color {
            r: 0.03,
            g: 0.07,
            b: 0.12,
            a: 1.0,
        });
        assert_eq!(graph.pass_count(), 1);
        assert_eq!(color_array(graph.clear_pass().1), [0.03, 0.07, 0.12, 1.0]);
    }
}
