use litd_engine::{
    EngineError,
    render::{
        editor_world::EditorWorldCameraState,
        font::{FontAtlasBuildRequest, reference_windows_font_path},
        runtime_text::{FontAtlasCache, RuntimeTextScene, build_runtime_text_plan},
        runtime_text_gpu::RuntimeTextGpuRenderer,
        ui::UiRenderSettings,
    },
};

use crate::runtime_host_module::RuntimeTextSnapshot;

const MAX_RUNTIME_TEXT_QUADS: usize = 4_096;
const RUNTIME_FONT_PX: f32 = 40.0;
const RUNTIME_FONT_CELL_PX: u32 = 64;
const RUNTIME_FONT_SPREAD_PX: u32 = 8;
const RUNTIME_FONT_COLUMNS: u32 = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RuntimeTextFrameStats {
    pub(super) session_tick: u64,
    pub(super) label_count: usize,
    pub(super) damage_number_count: usize,
    pub(super) rendered_count: usize,
    pub(super) off_screen_count: usize,
    pub(super) glyph_quad_count: u32,
    pub(super) vertex_count: u32,
    pub(super) plan_fnv1a64: String,
}

pub(super) struct GameRuntimeTextRenderer {
    cache: FontAtlasCache,
    request: FontAtlasBuildRequest,
    gpu: RuntimeTextGpuRenderer,
}

impl GameRuntimeTextRenderer {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_format: wgpu::TextureFormat,
    ) -> Result<Self, EngineError> {
        // The packaged Windows host uses the installed system font as a required
        // runtime dependency. FontAtlasCache fails loud if it is absent or invalid.
        let request = FontAtlasBuildRequest::new(
            reference_windows_font_path(),
            (32_u8..=126).map(char::from).collect(),
            RUNTIME_FONT_PX,
            RUNTIME_FONT_CELL_PX,
            RUNTIME_FONT_SPREAD_PX,
            RUNTIME_FONT_COLUMNS,
        );
        let mut cache = FontAtlasCache::new();
        let atlas = cache.get_or_build(request.clone())?;
        let gpu = RuntimeTextGpuRenderer::new(
            device,
            queue,
            target_format,
            atlas.as_ref(),
            MAX_RUNTIME_TEXT_QUADS,
        )?;
        Ok(Self {
            cache,
            request,
            gpu,
        })
    }

    pub(super) fn render(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        viewport: [u32; 2],
        camera: EditorWorldCameraState,
        snapshot: &RuntimeTextSnapshot,
    ) -> Result<RuntimeTextFrameStats, EngineError> {
        let settings = UiRenderSettings {
            viewport_width: viewport[0] as f32,
            viewport_height: viewport[1] as f32,
        };
        let scene = RuntimeTextScene {
            settings,
            view_projection: camera
                .checked_view_projection(settings.viewport_width / settings.viewport_height)?,
            labels: snapshot.labels.clone(),
            damage_numbers: snapshot.damage_numbers.clone(),
        };
        let plan = build_runtime_text_plan(&mut self.cache, &self.request, &scene)?;
        let gpu = self.gpu.render(queue, encoder, target, viewport, &plan)?;
        Ok(RuntimeTextFrameStats {
            session_tick: snapshot.session_tick,
            label_count: snapshot.labels.len(),
            damage_number_count: snapshot.damage_numbers.len(),
            rendered_count: plan.rendered_count,
            off_screen_count: plan.off_screen_count,
            glyph_quad_count: gpu.quad_count,
            vertex_count: gpu.vertex_count,
            plan_fnv1a64: plan.fnv1a64,
        })
    }
}
