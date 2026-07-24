use std::{sync::Arc, time::Instant};

use litd_engine::{
    EngineError,
    determinism_boundary::{HotPathPhase, enter_hot_path},
    game_package::RuntimePackageReadback,
    gpu::{GpuContext, engine_instance_descriptor},
    input::{ACTION_CAMERA_FORWARD, ACTION_CAMERA_LEFT, ACTION_CAMERA_RIGHT, InputState},
    math::Vec3,
    render::{
        FrameBudget, FrameStats, RendererInfo, SurfaceRendererInfo,
        editor_world::{
            EditorViewportRect, EditorWorldCameraState, EditorWorldLayerVisibility,
            EditorWorldRenderEvidence, EditorWorldRenderer, PrepareFrameMetricsArgs,
        },
    },
};
use winit::{dpi::PhysicalSize, window::Window};

const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.018,
    g: 0.026,
    b: 0.040,
    a: 1.0,
};

pub struct GameRuntimeRenderer {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    context: GpuContext,
    config: wgpu::SurfaceConfiguration,
    world_renderer: EditorWorldRenderer,
    frame_index: u64,
    budget: FrameBudget,
    base_camera_distance: f32,
    camera_distance: f32,
    camera_yaw_degrees: f32,
    /// Internal (pre-upscale) render resolution derived from the graphics config's
    /// FSR upscale settings (#1741). When upscale is enabled and non-native this is
    /// smaller than the surface; when disabled it equals the surface size. The live
    /// frame graph does not yet host the reconstruction pass (no motion vectors from
    /// the world renderer), so this is currently reported for state readback and is
    /// the value a future offscreen render pass will render the world at.
    internal_render_size: (u32, u32),
    // #1485 finding 5 (game-side residual): adapter report + surface-format/present-mode strings
    // change only on (re)configure, never per frame. Cache them so `info()` (called every frame,
    // folded into the FSV snapshot) never re-clones the adapter nor re-runs `format!("{:?}", …)`.
    surface_info: SurfaceRendererInfo,
    /// When true, wrap each frame's GPU work in a validation error scope and
    /// block on `pop_error_scope`. This is a diagnostics aid (`--gpu-validation`)
    /// only: the release frame path must not block on a GPU roundtrip per frame
    /// (#1460). Construction-time validation always runs regardless.
    gpu_validation_each_frame: bool,
}

impl GameRuntimeRenderer {
    pub async fn new(
        window: Arc<Window>,
        package: &RuntimePackageReadback,
        quality: Option<litd_engine::performance_quality::GraphicsQualitySettings>,
        gpu_validation_each_frame: bool,
    ) -> Result<Self, EngineError> {
        // Prefer the live inner size; fall back to a drawable default if Windows
        // reports 0x0 before the first non-zero resize (same class as surface suspend).
        let size = drawable_size(window.inner_size()).unwrap_or(PhysicalSize::new(1280, 720));
        let instance = wgpu::Instance::new(&engine_instance_descriptor());
        let surface = instance.create_surface(window.clone())?;
        let context = GpuContext::new_for_surface(instance, &surface).await?;
        let config = surface
            .get_default_config(context.adapter(), size.width, size.height)
            .ok_or(EngineError::NoSurfaceConfig {
                width: size.width,
                height: size.height,
            })?;
        surface.configure(context.device(), &config);
        context
            .device()
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let world_renderer = EditorWorldRenderer::new(
            context.device(),
            context.queue(),
            config.format,
            size.width,
            size.height,
        )?;
        if let Some(error) = context.device().pop_error_scope().await {
            return Err(EngineError::EditorWorldRendererInvalidConfig {
                field: "runtime_world.wgpu_validation".to_string(),
                reason: error.to_string(),
            });
        }
        let base_camera_distance = base_camera_distance(package);
        let budget = quality
            .map(|quality| quality.frame_budget())
            .unwrap_or_default();
        // #1741: read the FSR upscale settings from the graphics config and derive
        // the internal render resolution the world should render at. This is the
        // real runtime consumer of `GraphicsQualitySettings::upscale`; a config with
        // an invalid upscale knob fails loud here at construction rather than
        // silently rendering at native. Absent a quality config, render native.
        let internal_render_size = match quality {
            Some(quality) => quality.internal_render_dimensions()?,
            None => (config.width, config.height),
        };
        tracing::info!(
            surface_width = config.width,
            surface_height = config.height,
            internal_render_width = internal_render_size.0,
            internal_render_height = internal_render_size.1,
            upscale_enabled = quality.map(|q| q.upscale.enabled).unwrap_or(false),
            "runtime renderer upscale config"
        );
        let surface_info = SurfaceRendererInfo::from_surface(&context, &config);
        Ok(Self {
            window,
            surface,
            context,
            config,
            world_renderer,
            frame_index: 0,
            budget,
            base_camera_distance,
            camera_distance: base_camera_distance,
            camera_yaw_degrees: package_yaw(package),
            gpu_validation_each_frame,
            surface_info,
            internal_render_size,
        })
    }

    pub fn info(&self) -> RendererInfo {
        RendererInfo {
            gpu_context_id: self.context.context_id(),
            // #1485 finding 5: read the cached, surface-derived allocations instead of re-cloning
            // the adapter report and re-running `format!("{:?}", …)` every frame.
            adapter: self.surface_info.adapter.clone(),
            surface_format: self.surface_info.surface_format.clone(),
            present_mode: self.surface_info.present_mode.clone(),
            width: self.config.width,
            height: self.config.height,
            // #1741: the config-derived internal (pre-upscale) render resolution,
            // surfaced into the persisted runtime state for FSV readback.
            internal_render_width: self.internal_render_size.0,
            internal_render_height: self.internal_render_size.1,
            render_graph_passes: self.world_renderer.render_graph_passes(),
            clear_color: color_array(CLEAR_COLOR),
            budget: self.budget,
        }
    }

    pub fn render_frame(
        &mut self,
        input: &InputState,
    ) -> Result<(FrameStats, RendererInfo), EngineError> {
        let _hot_path = enter_hot_path(HotPathPhase::RenderFrame);
        self.sync_window_size()?;
        // Do not acquire/present while Windows has the surface at 0x0.
        if drawable_size(self.window.inner_size()).is_none() {
            return Ok((
                FrameStats {
                    frame_index: self.frame_index,
                    gpu_context_id: self.context.context_id(),
                    width: self.config.width,
                    height: self.config.height,
                    render_graph_passes: self.world_renderer.render_graph_passes(),
                    draw_calls: 0,
                    allocations: 0,
                    frame_ns: 0,
                    clear_color: color_array(CLEAR_COLOR),
                    budget: self.budget,
                    budget_ok: true,
                },
                self.info(),
            ));
        }
        self.update_camera_from_input(input);
        let started = Instant::now();
        let alloc_start = litd_engine::frame_alloc::allocation_count();
        let viewport = EditorViewportRect::new(0, 0, self.config.width, self.config.height)?;
        let camera = self.camera();
        let layers = EditorWorldLayerVisibility::default();
        // #1485 finding 3: the per-frame loop only needs `draw_calls`; the allocation-heavy
        // EditorWorldRenderEvidence is rebuilt on demand at heartbeat/transition cadence via
        // `frame_evidence()` (below), NOT every frame.
        let metrics = self
            .world_renderer
            .prepare_frame_metrics(PrepareFrameMetricsArgs {
                device: self.context.device(),
                queue: self.context.queue(),
                surface_width: self.config.width,
                surface_height: self.config.height,
                viewport,
                camera,
                layers,
            })?;
        if self.gpu_validation_each_frame {
            self.context
                .device()
                .push_error_scope(wgpu::ErrorFilter::Validation);
        }
        let mut encoder =
            self.context
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("litd-game-runtime-frame-encoder"),
                });
        let surface_texture = self.acquire_surface_texture()?;
        let view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.world_renderer
            .render(&mut encoder, &view, viewport, CLEAR_COLOR, layers);
        self.context.queue().submit([encoder.finish()]);
        // Per-frame GPU validation is a blocking device roundtrip; keep it behind
        // the `--gpu-validation` diagnostics flag so the release frame path never
        // stalls on it (#1460). Construction-time validation still runs in `new`.
        if self.gpu_validation_each_frame
            && let Some(error) = pollster::block_on(self.context.device().pop_error_scope())
        {
            return Err(EngineError::EditorWorldRendererInvalidConfig {
                field: "runtime_world.frame_wgpu_validation".to_string(),
                reason: error.to_string(),
            });
        }
        self.window.pre_present_notify();
        surface_texture.present();

        self.frame_index += 1;
        let draw_calls = metrics.draw_calls;
        // #1532: REAL per-frame heap-allocation count via the global CountingAllocator.
        let allocations = litd_engine::frame_alloc::frame_delta(alloc_start);
        tracing::debug!(frame_allocations = allocations, draw_calls, "frame budget");
        let stats = FrameStats {
            frame_index: self.frame_index,
            gpu_context_id: self.context.context_id(),
            width: self.config.width,
            height: self.config.height,
            render_graph_passes: self.world_renderer.render_graph_passes(),
            draw_calls,
            allocations,
            frame_ns: started.elapsed().as_nanos(),
            clear_color: color_array(CLEAR_COLOR),
            budget: self.budget,
            budget_ok: self.budget.is_within(draw_calls, allocations),
        };
        Ok((stats, self.info()))
    }

    /// #1485 finding 3: rebuild the full world-render evidence on demand (at heartbeat/transition
    /// cadence), from the last `prepare_frame_metrics` inputs + current renderer state. `None`
    /// before the first frame. This replaces the per-frame evidence that `render_frame` used to
    /// return and the host stashed every frame.
    pub fn frame_evidence(&self) -> Option<EditorWorldRenderEvidence> {
        self.world_renderer.last_frame_evidence()
    }

    pub fn resize(&mut self, size: PhysicalSize<u32>) -> Result<(), EngineError> {
        // Windows emits Resized(0x0) on minimize / DPI / show-hide transitions.
        // Match the editor surface-suspend path: keep the last drawable config and
        // do not fail-closed the whole runtime (visible skirmish was dying ~12s in).
        let Some(size) = drawable_size(size) else {
            tracing::info!(
                code = "LITD-RUNTIME-SURFACE-SUSPENDED",
                width = size.width,
                height = size.height,
                "runtime surface suspended until a non-zero resize arrives"
            );
            return Ok(());
        };
        if self.config.width == size.width && self.config.height == size.height {
            return Ok(());
        }
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(self.context.device(), &self.config);
        // Keep the cached surface-derived info in lockstep with every reconfigure (#1485 f5).
        self.surface_info = SurfaceRendererInfo::from_surface(&self.context, &self.config);
        Ok(())
    }

    pub fn request_redraw(&self) {
        self.window.request_redraw();
    }

    pub fn camera(&self) -> EditorWorldCameraState {
        EditorWorldCameraState {
            target_world: Vec3::ZERO,
            distance: self.camera_distance,
            yaw_degrees: self.camera_yaw_degrees,
            pitch_degrees: -62.0,
        }
    }

    pub fn frame_duration_hint() -> std::time::Duration {
        std::time::Duration::from_millis(16)
    }

    fn acquire_surface_texture(&mut self) -> Result<wgpu::SurfaceTexture, EngineError> {
        match self.surface.get_current_texture() {
            Ok(texture) => Ok(texture),
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(self.context.device(), &self.config);
                Ok(self.surface.get_current_texture()?)
            }
            Err(err) => Err(err.into()),
        }
    }

    fn sync_window_size(&mut self) -> Result<(), EngineError> {
        let size = self.window.inner_size();
        // Zero-size windows are suspended; leave the last drawable surface config.
        if drawable_size(size).is_none() {
            return Ok(());
        }
        if self.config.width != size.width || self.config.height != size.height {
            self.resize(size)?;
        }
        Ok(())
    }

    fn update_camera_from_input(&mut self, input: &InputState) {
        if input.action_state(ACTION_CAMERA_FORWARD).down {
            self.camera_distance = (self.camera_distance - 2.0).max(72.0);
        } else {
            self.camera_distance = (self.camera_distance + 0.5).min(self.base_camera_distance);
        }
        if input.action_state(ACTION_CAMERA_LEFT).down {
            self.camera_yaw_degrees -= 1.5;
        }
        if input.action_state(ACTION_CAMERA_RIGHT).down {
            self.camera_yaw_degrees += 1.5;
        }
    }
}

fn base_camera_distance(package: &RuntimePackageReadback) -> f32 {
    let asset_bias = package.asset_count.min(8) as f32 * 3.0;
    118.0 - asset_bias
}

fn package_yaw(package: &RuntimePackageReadback) -> f32 {
    let prefix = package
        .document_fingerprint
        .get(0..4)
        .and_then(|value| u16::from_str_radix(value, 16).ok())
        .unwrap_or(0);
    f32::from(prefix % 360)
}

/// Drawable (non-zero) physical size, or `None` when Windows reports a suspended surface.
fn drawable_size(size: PhysicalSize<u32>) -> Option<PhysicalSize<u32>> {
    if size.width == 0 || size.height == 0 {
        None
    } else {
        Some(size)
    }
}

fn color_array(color: wgpu::Color) -> [f64; 4] {
    [color.r, color.g, color.b, color.a]
}
