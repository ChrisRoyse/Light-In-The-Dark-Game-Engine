use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use egui_wgpu::{Renderer, ScreenDescriptor};
use litd_editor::asset_scene::load_default_editor_world_asset_scene;
use litd_engine::{
    EngineError,
    gpu::AdapterReport,
    render::{
        FrameBudget, FrameStats, RendererInfo,
        editor_world::{EditorWorldRenderEvidence, EditorWorldRenderer},
    },
};
use winit::{dpi::PhysicalSize, event::WindowEvent, window::Window};

use crate::main_editor_ui::{EditorShellRuntime, EditorShellRuntimeEvidence};

const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.018,
    g: 0.023,
    b: 0.034,
    a: 1.0,
};

pub struct EguiEditorRenderer {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    adapter: AdapterReport,
    egui_ctx: egui::Context,
    egui_state: egui_winit::State,
    egui_renderer: Renderer,
    world_renderer: EditorWorldRenderer,
    shell: EditorShellRuntime,
    budget: FrameBudget,
    frame_index: u64,
}

impl EguiEditorRenderer {
    pub async fn new(window: Arc<Window>) -> Result<Self, EngineError> {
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
                    label: Some("litd-editor-egui-device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                    memory_hints: wgpu::MemoryHints::Performance,
                },
                None,
            )
            .await?;
        let mut config = surface
            .get_default_config(&adapter, size.width, size.height)
            .ok_or(EngineError::NoSurfaceConfig {
                width: size.width,
                height: size.height,
            })?;
        config.format = preferred_egui_surface_format(&surface, &adapter)?;
        surface.configure(&device, &config);

        let egui_ctx = egui::Context::default();
        apply_editor_style(&egui_ctx);
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            window.as_ref(),
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(device.limits().max_texture_dimension_2d as usize),
        );
        let egui_renderer = Renderer::new(&device, config.format, None, 1, false);
        let asset_scene = load_default_editor_world_asset_scene()?;
        let shell = EditorShellRuntime::new_with_world_scene_primitives(
            size.width,
            size.height,
            asset_scene.report.triangle_count as u32,
        )?;
        let world_renderer = EditorWorldRenderer::new_with_scene(
            &device,
            &queue,
            config.format,
            size.width,
            size.height,
            asset_scene.scene,
        )?;

        Ok(Self {
            window,
            surface,
            device,
            queue,
            config,
            adapter: adapter_info,
            egui_ctx,
            egui_state,
            egui_renderer,
            world_renderer,
            shell,
            budget: FrameBudget::default(),
            frame_index: 0,
        })
    }

    pub fn info(&self) -> RendererInfo {
        RendererInfo {
            adapter: self.adapter.clone(),
            surface_format: format!("{:?}", self.config.format),
            present_mode: format!("{:?}", self.config.present_mode),
            width: self.config.width,
            height: self.config.height,
            render_graph_passes: 2,
            clear_color: color_array(CLEAR_COLOR),
            budget: self.budget,
        }
    }

    pub fn shell_evidence(&self) -> EditorShellRuntimeEvidence {
        self.shell.evidence()
    }

    pub fn handle_window_event(&mut self, event: &WindowEvent) {
        let _ = self.egui_state.on_window_event(&self.window, event);
    }

    pub fn resize(&mut self, size: PhysicalSize<u32>) -> Result<(), EngineError> {
        let size = non_zero_size(size)?;
        if self.config.width == size.width && self.config.height == size.height {
            return Ok(());
        }
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(&self.device, &self.config);
        self.shell.rebuild_for_size(size.width, size.height)?;
        Ok(())
    }

    pub fn render_frame(
        &mut self,
    ) -> Result<
        (
            FrameStats,
            RendererInfo,
            EditorShellRuntimeEvidence,
            EditorWorldRenderEvidence,
        ),
        EngineError,
    > {
        self.sync_window_size()?;
        let started = Instant::now();
        let raw_input = self.egui_state.take_egui_input(&self.window);
        let egui_ctx = self.egui_ctx.clone();
        let full_output = egui_ctx.run(raw_input, |ctx| {
            self.shell.show(ctx);
        });
        self.egui_state
            .handle_platform_output(&self.window, full_output.platform_output);
        let pixels_per_point = full_output.pixels_per_point;
        let paint_jobs = self
            .egui_ctx
            .tessellate(full_output.shapes, pixels_per_point);
        let screen_descriptor = ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point,
        };
        let world_viewport = self
            .shell
            .viewport_rect_for_surface(self.config.width, self.config.height)?;
        let world_camera = self.shell.world_camera_state();
        let world_evidence = self.world_renderer.prepare_frame(
            &self.device,
            &self.queue,
            self.config.width,
            self.config.height,
            world_viewport,
            world_camera,
        )?;
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("litd-editor-egui-encoder"),
            });
        for (id, image_delta) in &full_output.textures_delta.set {
            self.egui_renderer
                .update_texture(&self.device, &self.queue, *id, image_delta);
        }
        let user_commands = self.egui_renderer.update_buffers(
            &self.device,
            &self.queue,
            &mut encoder,
            &paint_jobs,
            &screen_descriptor,
        );
        let surface_texture = self.acquire_surface_texture()?;
        let view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        {
            let mut world_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("litd-editor-world-render-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(CLEAR_COLOR),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(self.world_renderer.depth_attachment()),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            self.world_renderer.draw(&mut world_pass, world_viewport);
        }
        {
            let render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("litd-editor-egui-render-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            self.egui_renderer.render(
                &mut render_pass.forget_lifetime(),
                &paint_jobs,
                &screen_descriptor,
            );
        }
        self.queue
            .submit(user_commands.into_iter().chain([encoder.finish()]));
        for id in &full_output.textures_delta.free {
            self.egui_renderer.free_texture(id);
        }
        self.window.pre_present_notify();
        surface_texture.present();

        self.frame_index += 1;
        let draw_calls = world_evidence.draw_calls + u32::from(!paint_jobs.is_empty());
        let stats = FrameStats {
            frame_index: self.frame_index,
            width: self.config.width,
            height: self.config.height,
            render_graph_passes: 2,
            draw_calls,
            allocations: 0,
            frame_ns: started.elapsed().as_nanos(),
            clear_color: color_array(CLEAR_COLOR),
            budget: self.budget,
            budget_ok: draw_calls <= self.budget.max_draw_calls,
        };
        Ok((stats, self.info(), self.shell.evidence(), world_evidence))
    }

    pub fn request_redraw(&self) {
        self.window.request_redraw();
    }

    pub fn frame_duration_hint() -> Duration {
        Duration::from_millis(16)
    }

    fn acquire_surface_texture(&mut self) -> Result<wgpu::SurfaceTexture, EngineError> {
        match self.surface.get_current_texture() {
            Ok(texture) => Ok(texture),
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.device, &self.config);
                Ok(self.surface.get_current_texture()?)
            }
            Err(err) => Err(err.into()),
        }
    }

    fn sync_window_size(&mut self) -> Result<(), EngineError> {
        let size = non_zero_size(self.window.inner_size())?;
        if self.config.width != size.width || self.config.height != size.height {
            self.resize(size)?;
        }
        Ok(())
    }
}

fn apply_editor_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = egui::Color32::from_rgb(18, 24, 35);
    style.visuals.window_fill = egui::Color32::from_rgb(20, 26, 36);
    style.visuals.extreme_bg_color = egui::Color32::from_rgb(7, 10, 16);
    style.visuals.selection.bg_fill = egui::Color32::from_rgb(108, 78, 35);
    style.visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(34, 43, 58);
    style.visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(58, 63, 75);
    style.visuals.widgets.active.bg_fill = egui::Color32::from_rgb(116, 84, 38);
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 6.0);
    ctx.set_style(style);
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

fn preferred_egui_surface_format(
    surface: &wgpu::Surface<'_>,
    adapter: &wgpu::Adapter,
) -> Result<wgpu::TextureFormat, EngineError> {
    let capabilities = surface.get_capabilities(adapter);
    capabilities
        .formats
        .iter()
        .copied()
        .find(|format| {
            matches!(
                format,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
            )
        })
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.renderer.surface_format".to_string(),
            reason: format!(
                "egui/wgpu requires Bgra8Unorm or Rgba8Unorm; adapter exposed {:?}",
                capabilities.formats
            ),
        })
}

fn color_array(color: wgpu::Color) -> [f64; 4] {
    [color.r, color.g, color.b, color.a]
}
