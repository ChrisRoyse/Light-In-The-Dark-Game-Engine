use std::{
    env,
    sync::Arc,
    time::{Duration, Instant},
};

use egui_wgpu::{Renderer, RendererOptions, ScreenDescriptor};
use litd_editor::asset_scene::{
    EditorAssetSceneReport, EditorWorldMapReport, load_default_editor_world_asset_scene,
};
use litd_engine::{
    EngineError,
    gpu::{AdapterReport, engine_instance_descriptor},
    render::{
        FrameBudget, FrameStats, RendererInfo,
        editor_world::{EditorWorldRenderEvidence, EditorWorldRenderer},
    },
};
use tracing::info;
use winit::{dpi::PhysicalSize, event::WindowEvent, window::Window};

use crate::main_editor_ui::{
    EditorShellRuntime, EditorShellRuntimeEvidence, logical_surface_size_from_physical,
    validate_pixels_per_point,
};
use crate::main_egui_scale::{drawable_size, editor_chrome_zoom_factor, non_zero_size};
use crate::main_egui_style::apply_editor_style;
use crate::main_egui_surface::{adapter_report, color_array, preferred_egui_surface_format};
use crate::main_egui_window::{corrected_minimum_size, request_minimum_inner_size};

const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.055,
    g: 0.071,
    b: 0.086,
    a: 1.0,
};
const MINIMAP_PROFILE_ENV: &str = "LITD_EDITOR_MINIMAP_PROFILE";
const MINIMAP_PROFILE_DEFAULT: &str = "default";
const MINIMAP_PROFILE_EMPTY_AUTHORING: &str = "empty_authoring";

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
    egui_chrome_zoom_factor: f32,
    egui_pixels_per_point: f32,
    budget: FrameBudget,
    frame_index: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceResizeState {
    Drawable { width: u32, height: u32 },
    Suspended { width: u32, height: u32 },
}

impl EguiEditorRenderer {
    pub async fn new(window: Arc<Window>) -> Result<Self, EngineError> {
        let size = non_zero_size(window.inner_size())?;
        let instance = wgpu::Instance::new(&engine_instance_descriptor());
        let surface = instance.create_surface(window.clone())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: Some(&surface),
            })
            .await?;
        let adapter_info = adapter_report(&adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("litd-editor-egui-device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
            })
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
        let chrome_zoom_factor = editor_chrome_zoom_factor(size)?;
        egui_ctx.set_zoom_factor(chrome_zoom_factor);
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            window.as_ref(),
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(device.limits().max_texture_dimension_2d as usize),
        );
        let pixels_per_point = target_pixels_per_point(window.as_ref(), chrome_zoom_factor)?;
        let (logical_width, logical_height) =
            logical_surface_size_from_physical(size.width, size.height, pixels_per_point)?;
        let egui_renderer = Renderer::new(&device, config.format, RendererOptions::default());
        let asset_scene = load_default_editor_world_asset_scene()?;
        let shell_scene_report = editor_shell_scene_report(&asset_scene.report)?;
        let shell = EditorShellRuntime::new_with_world_scene_report(
            logical_width,
            logical_height,
            &shell_scene_report,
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
            egui_chrome_zoom_factor: chrome_zoom_factor,
            egui_pixels_per_point: pixels_per_point,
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

    pub fn shell_evidence(&self) -> Result<EditorShellRuntimeEvidence, EngineError> {
        self.shell.evidence_for_render_target(
            self.config.width,
            self.config.height,
            self.egui_pixels_per_point,
        )
    }

    pub fn handle_window_event(&mut self, event: &WindowEvent) {
        let _ = self.egui_state.on_window_event(&self.window, event);
    }

    pub fn chrome_zoom_factor(&self) -> f32 {
        self.egui_chrome_zoom_factor
    }

    pub fn resize(
        &mut self,
        requested_size: PhysicalSize<u32>,
    ) -> Result<SurfaceResizeState, EngineError> {
        let Some(size) = drawable_size(requested_size) else {
            return Ok(SurfaceResizeState::Suspended {
                width: requested_size.width,
                height: requested_size.height,
            });
        };
        let chrome_zoom_factor = self.sync_editor_chrome_zoom(size)?;
        let pixels_per_point = target_pixels_per_point(self.window.as_ref(), chrome_zoom_factor)?;
        if let Some(corrected_size) = corrected_minimum_size(size, pixels_per_point) {
            request_minimum_inner_size(self.window.as_ref(), size, corrected_size);
            return Ok(SurfaceResizeState::Suspended {
                width: size.width,
                height: size.height,
            });
        }
        if self.config.width == size.width
            && self.config.height == size.height
            && (self.egui_pixels_per_point - pixels_per_point).abs() <= f32::EPSILON
        {
            return Ok(SurfaceResizeState::Drawable {
                width: size.width,
                height: size.height,
            });
        }
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(&self.device, &self.config);
        self.egui_pixels_per_point = pixels_per_point;
        let (logical_width, logical_height) =
            logical_surface_size_from_physical(size.width, size.height, pixels_per_point)?;
        self.shell.rebuild_for_size(logical_width, logical_height)?;
        self.log_shell_surface_evidence("resize", chrome_zoom_factor)?;
        Ok(SurfaceResizeState::Drawable {
            width: size.width,
            height: size.height,
        })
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
        self.sync_egui_scale(pixels_per_point)?;
        let paint_jobs = self
            .egui_ctx
            .tessellate(full_output.shapes, pixels_per_point);
        let screen_descriptor = ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point,
        };
        let world_viewport = self.shell.viewport_rect_for_surface(
            self.config.width,
            self.config.height,
            pixels_per_point,
        )?;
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
                    depth_slice: None,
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
                    depth_slice: None,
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
        let shell_evidence = self.shell.evidence_for_render_target(
            self.config.width,
            self.config.height,
            pixels_per_point,
        )?;
        Ok((stats, self.info(), shell_evidence, world_evidence))
    }

    pub fn request_redraw(&self) {
        self.window.request_redraw();
    }

    pub fn surface_resize_state(&self) -> SurfaceResizeState {
        let size = self.window.inner_size();
        match drawable_size(size) {
            Some(size) if corrected_minimum_size(size, self.egui_pixels_per_point).is_none() => {
                SurfaceResizeState::Drawable {
                    width: size.width,
                    height: size.height,
                }
            }
            Some(size) => SurfaceResizeState::Suspended {
                width: size.width,
                height: size.height,
            },
            None => SurfaceResizeState::Suspended {
                width: size.width,
                height: size.height,
            },
        }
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
        let requested_size = self.window.inner_size();
        let Some(size) = drawable_size(requested_size) else {
            return Err(EngineError::InvalidSurfaceSize {
                width: requested_size.width,
                height: requested_size.height,
            });
        };
        let chrome_zoom_factor = self.sync_editor_chrome_zoom(size)?;
        let pixels_per_point = target_pixels_per_point(self.window.as_ref(), chrome_zoom_factor)?;
        if self.config.width != size.width
            || self.config.height != size.height
            || (self.egui_pixels_per_point - pixels_per_point).abs() > f32::EPSILON
        {
            self.resize(size)?;
        }
        Ok(())
    }

    fn sync_egui_scale(&mut self, pixels_per_point: f32) -> Result<(), EngineError> {
        validate_pixels_per_point(pixels_per_point)?;
        if (self.egui_pixels_per_point - pixels_per_point).abs() <= f32::EPSILON {
            return Ok(());
        }
        self.egui_pixels_per_point = pixels_per_point;
        let (logical_width, logical_height) = logical_surface_size_from_physical(
            self.config.width,
            self.config.height,
            pixels_per_point,
        )?;
        self.shell.rebuild_for_size(logical_width, logical_height)?;
        self.log_shell_surface_evidence("scale_change", self.egui_chrome_zoom_factor)
    }

    fn sync_editor_chrome_zoom(&mut self, size: PhysicalSize<u32>) -> Result<f32, EngineError> {
        let chrome_zoom_factor = editor_chrome_zoom_factor(size)?;
        let previous = self.egui_chrome_zoom_factor;
        if (previous - chrome_zoom_factor).abs() > f32::EPSILON {
            self.egui_ctx.set_zoom_factor(chrome_zoom_factor);
            self.egui_chrome_zoom_factor = chrome_zoom_factor;
            info!(
                previous_chrome_zoom_factor = previous,
                chrome_zoom_factor,
                physical_width = size.width,
                physical_height = size.height,
                "editor chrome zoom adjusted for current native window size"
            );
        }
        Ok(chrome_zoom_factor)
    }

    fn log_shell_surface_evidence(
        &self,
        event: &'static str,
        chrome_zoom_factor: f32,
    ) -> Result<(), EngineError> {
        let evidence = self.shell.evidence_for_render_target(
            self.config.width,
            self.config.height,
            self.egui_pixels_per_point,
        )?;
        info!(
            event,
            shell_chrome_zoom_factor = chrome_zoom_factor,
            shell_logical_surface_size = %evidence.logical_surface_size,
            shell_physical_surface_size = %evidence.physical_surface_size,
            shell_pixels_per_point = evidence.pixels_per_point,
            shell_viewport_rect = %evidence.viewport_rect,
            shell_viewport_rect_physical = %evidence.viewport_rect_physical,
            shell_dock_panels_physical = %evidence.dock_panels_physical,
            shell_minimap_rect_physical = %evidence.minimap_rect_physical,
            shell_status_rect_physical = %evidence.status_rect_physical,
            "editor shell surface evidence"
        );
        Ok(())
    }
}

fn target_pixels_per_point(window: &Window, chrome_zoom_factor: f32) -> Result<f32, EngineError> {
    validate_pixels_per_point(chrome_zoom_factor)?;
    let pixels_per_point = window.scale_factor() as f32 * chrome_zoom_factor;
    validate_pixels_per_point(pixels_per_point)?;
    Ok(pixels_per_point)
}

fn editor_shell_scene_report(
    report: &EditorAssetSceneReport,
) -> Result<EditorAssetSceneReport, EngineError> {
    match env::var(MINIMAP_PROFILE_ENV) {
        Ok(value) => match normalize_minimap_profile(&value).as_str() {
            MINIMAP_PROFILE_DEFAULT => Ok(report.clone()),
            MINIMAP_PROFILE_EMPTY_AUTHORING => empty_authoring_minimap_report(report),
            _ => Err(EngineError::UiRenderInvalidConfig {
                field: "editor.minimap.profile".to_string(),
                reason: format!(
                    "unknown {MINIMAP_PROFILE_ENV} '{value}'; expected '{MINIMAP_PROFILE_DEFAULT}' or '{MINIMAP_PROFILE_EMPTY_AUTHORING}'"
                ),
            }),
        },
        Err(env::VarError::NotPresent) => Ok(report.clone()),
        Err(err) => Err(EngineError::UiRenderInvalidConfig {
            field: "editor.minimap.profile".to_string(),
            reason: format!("{MINIMAP_PROFILE_ENV}: {err}"),
        }),
    }
}

fn empty_authoring_minimap_report(
    report: &EditorAssetSceneReport,
) -> Result<EditorAssetSceneReport, EngineError> {
    let mut report = report.clone();
    report.world_map = EditorWorldMapReport::new(
        report.world_map.source_kind.clone(),
        report.world_map.bounds_min,
        report.world_map.bounds_max,
        report.world_map.outline.clone(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )?;
    Ok(report)
}

fn normalize_minimap_profile(value: &str) -> String {
    value.trim().to_ascii_lowercase().replace([' ', '-'], "_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimap_profile_normalization_accepts_cli_friendly_spellings() {
        assert_eq!(
            normalize_minimap_profile(" empty-authoring "),
            MINIMAP_PROFILE_EMPTY_AUTHORING
        );
        assert_eq!(
            normalize_minimap_profile("DEFAULT"),
            MINIMAP_PROFILE_DEFAULT
        );
    }
}
