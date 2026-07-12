//! Headless GPU render + pixel readback of the whole concealment VFX gallery
//! (#1627, #800). Builds one validated drive per state, packs it into the shared
//! params uniform, renders every effect into its own stripe of an offscreen
//! target on a real wgpu device, and measures each stripe's pixels. This is the
//! pixel-level source of truth the FSV example and GPU test read back.

use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};

use crate::{EngineError, gpu::GpuContext};

use super::params::{ConcealmentMaterial, default_material, validate_material};
use super::render_gpu_image::{ConcealmentGpuImage, ConcealmentRegionMetrics};
use super::state::{CONCEALMENT_VFX_STATES, ConcealmentVfxState};
use super::{CONCEALMENT_EFFECTS_WGSL, ConcealmentParamValue, concealment_error};

#[path = "render_gpu_wgpu.rs"]
mod render_gpu_wgpu;

use render_gpu_wgpu::render_state_stripes;

/// Max target area (guards a pathological drive from asking for a huge target).
const MAX_TARGET_PIXELS: u64 = 4096 * 4096;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(super) struct ConcealmentCameraGpu {
    view_proj: [f32; 16],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(super) struct ConcealmentParamsGpu {
    primary_color: [f32; 4],
    secondary_color: [f32; 4],
    params0: [f32; 4],
    params1: [f32; 4],
}

/// One state's draw: which fragment entry, which target stripe, packed params.
#[derive(Debug, Clone)]
pub(super) struct ConcealmentStatePass {
    pub fragment_entry: &'static str,
    pub region: [u32; 4],
    pub params: ConcealmentParamsGpu,
}

/// Per-state pixel-level readback: the stripe it rendered to plus its metrics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConcealmentStateReadback {
    pub state_id: String,
    pub display_name: String,
    pub fragment_entry: String,
    pub pass_id: String,
    pub metrics: ConcealmentRegionMetrics,
}

/// The rendered concealment gallery frame plus its structured stats.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConcealmentGpuFrame {
    pub image: ConcealmentGpuImage,
    pub stats: ConcealmentGpuStats,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConcealmentGpuStats {
    pub gpu_context_id: u64,
    pub adapter_name: String,
    pub backend: String,
    pub shader_bytes: usize,
    pub target_texture_format: String,
    pub width: u32,
    pub height: u32,
    pub state_count: usize,
    pub draw_calls: u32,
    pub executed_fragment_entries: Vec<String>,
    pub readback_bytes: usize,
    pub row_pitch: u32,
    pub output_checksum: String,
    /// Count of distinct per-stripe checksums: proves every effect differs.
    pub distinct_region_checksums: usize,
    pub states: Vec<ConcealmentStateReadback>,
}

/// Build every default-driven state, render the gallery headlessly, read it back.
pub async fn render_concealment_gallery_gpu(
    width: u32,
    height: u32,
) -> Result<ConcealmentGpuFrame, EngineError> {
    let context = GpuContext::new_headless().await?;
    render_concealment_gallery_gpu_with_context(&context, width, height).await
}

/// As [`render_concealment_gallery_gpu`] but on a caller-provided device, so a
/// test suite can amortize one GPU context across happy-path + edge cases.
pub async fn render_concealment_gallery_gpu_with_context(
    context: &GpuContext,
    width: u32,
    height: u32,
) -> Result<ConcealmentGpuFrame, EngineError> {
    let materials: Vec<ConcealmentMaterial> = CONCEALMENT_VFX_STATES
        .iter()
        .map(|s| default_material(*s))
        .collect();
    render_concealment_materials_gpu(context, width, height, &materials).await
}

/// Render an explicit set of concealment drives (used by the max/edge probes).
pub async fn render_concealment_materials_gpu(
    context: &GpuContext,
    width: u32,
    height: u32,
    materials: &[ConcealmentMaterial],
) -> Result<ConcealmentGpuFrame, EngineError> {
    validate_target(width, height, materials.len())?;
    for material in materials {
        validate_material(material)?;
    }
    let passes = build_passes(width, height, materials)?;
    let camera = ConcealmentCameraGpu {
        view_proj: [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
    };
    let readback = render_state_stripes(context, width, height, &camera, &passes)?;
    let image = ConcealmentGpuImage::from_pixels(width, height, readback.pixels);
    let mut states = Vec::with_capacity(passes.len());
    let mut checksums = std::collections::BTreeSet::new();
    for (material, pass) in materials.iter().zip(&passes) {
        let metrics = image.measure_region(pass.region);
        checksums.insert(metrics.checksum.clone());
        states.push(ConcealmentStateReadback {
            state_id: material.state.id().to_string(),
            display_name: material.state.display_name().to_string(),
            fragment_entry: pass.fragment_entry.to_string(),
            pass_id: material.state.pass().id().to_string(),
            metrics,
        });
    }
    let stats = ConcealmentGpuStats {
        gpu_context_id: context.context_id(),
        adapter_name: context.adapter_report().name.clone(),
        backend: context.adapter_report().backend.clone(),
        shader_bytes: CONCEALMENT_EFFECTS_WGSL.len(),
        target_texture_format: format!("{:?}", wgpu::TextureFormat::Rgba8Unorm),
        width,
        height,
        state_count: materials.len(),
        draw_calls: readback.executed_fragment_entries.len() as u32,
        executed_fragment_entries: readback.executed_fragment_entries,
        readback_bytes: readback.readback_bytes,
        row_pitch: readback.row_pitch,
        output_checksum: image.checksum(),
        distinct_region_checksums: checksums.len(),
        states,
    };
    Ok(ConcealmentGpuFrame { image, stats })
}

fn validate_target(width: u32, height: u32, count: usize) -> Result<(), EngineError> {
    if width == 0 || height == 0 {
        return Err(concealment_error(
            "gpu",
            "viewport",
            "width and height must be non-zero",
        ));
    }
    if width as u64 * height as u64 > MAX_TARGET_PIXELS {
        return Err(concealment_error(
            "gpu",
            "viewport",
            "width * height exceeds 4096*4096",
        ));
    }
    if count == 0 {
        return Err(concealment_error(
            "gpu",
            "materials",
            "at least one drive is required",
        ));
    }
    if width < count as u32 {
        return Err(concealment_error(
            "gpu",
            "materials",
            "target width must be at least the state count",
        ));
    }
    Ok(())
}

fn build_passes(
    width: u32,
    height: u32,
    materials: &[ConcealmentMaterial],
) -> Result<Vec<ConcealmentStatePass>, EngineError> {
    let count = materials.len();
    materials
        .iter()
        .enumerate()
        .map(|(index, material)| {
            Ok(ConcealmentStatePass {
                fragment_entry: material.state.fragment_entry(),
                region: stripe_region(index, count, width, height),
                params: pack_params(material)?,
            })
        })
        .collect()
}

fn stripe_region(index: usize, count: usize, width: u32, height: u32) -> [u32; 4] {
    let x0 = (index as u32 * width) / count as u32;
    let x1 = ((index as u32 + 1) * width) / count as u32;
    [x0, 0, x1 - x0, height]
}

/// Map a validated drive into the shared params uniform, per the WGSL usage
/// documented in `concealment_effects.wgsl`.
fn pack_params(material: &ConcealmentMaterial) -> Result<ConcealmentParamsGpu, EngineError> {
    use ConcealmentVfxState::*;
    let id = material.state.id();
    let black = [0.0, 0.0, 0.0, 1.0];
    let params = match material.state {
        CamouflageBlend => ConcealmentParamsGpu {
            primary_color: color(material, id, "body_color")?,
            secondary_color: color(material, id, "terrain_tint")?,
            params0: [
                scalar(material, id, "blend_strength")?,
                scalar(material, id, "lod_bias")?,
                0.0,
                0.0,
            ],
            params1: [0.0; 4],
        },
        DetectedShimmer => ConcealmentParamsGpu {
            primary_color: color(material, id, "rim_color")?,
            secondary_color: black,
            params0: [
                scalar(material, id, "distortion")?,
                scalar(material, id, "shimmer_speed")?,
                scalar(material, id, "chroma_aberration")?,
                0.0,
            ],
            params1: [0.0; 4],
        },
        DuoDimensionFlatten => ConcealmentParamsGpu {
            primary_color: color(material, id, "body_color")?,
            secondary_color: color(material, id, "seam_color")?,
            params0: [
                scalar(material, id, "desaturate")?,
                scalar(material, id, "seam_thinness")?,
                0.0,
                0.0,
            ],
            params1: [0.0; 4],
        },
        FaerieFireOutline => ConcealmentParamsGpu {
            primary_color: color(material, id, "rim_color")?,
            secondary_color: black,
            params0: [
                scalar(material, id, "rim_intensity")?,
                scalar(material, id, "pulse_speed")?,
                0.0,
                0.0,
            ],
            params1: [0.0; 4],
        },
        FaerieFogBurst => ConcealmentParamsGpu {
            primary_color: color(material, id, "fog_color")?,
            secondary_color: black,
            params0: [
                scalar(material, id, "density")?,
                scalar(material, id, "scroll_speed")?,
                0.0,
                0.0,
            ],
            params1: [0.0; 4],
        },
        TreeformSwap => ConcealmentParamsGpu {
            primary_color: color(material, id, "bark_color")?,
            secondary_color: color(material, id, "edge_color")?,
            params0: [
                scalar(material, id, "grow_progress")?,
                scalar(material, id, "dissolve_edge")?,
                0.0,
                0.0,
            ],
            params1: [0.0; 4],
        },
        DenialVolume => ConcealmentParamsGpu {
            primary_color: color(material, id, "smoke_color")?,
            secondary_color: black,
            params0: [
                scalar(material, id, "density")?,
                scalar(material, id, "turbulence")?,
                0.0,
                0.0,
            ],
            params1: [0.0; 4],
        },
        MaterializeTransition => ConcealmentParamsGpu {
            primary_color: color(material, id, "body_color")?,
            secondary_color: color(material, id, "edge_color")?,
            params0: [
                scalar(material, id, "progress")?,
                scalar(material, id, "edge_width")?,
                0.0,
                0.0,
            ],
            params1: [0.0; 4],
        },
        ShadowCrouchDarken => ConcealmentParamsGpu {
            primary_color: color(material, id, "body_color")?,
            secondary_color: color(material, id, "ambient_tint")?,
            params0: [scalar(material, id, "darken")?, 0.0, 0.0, 0.0],
            params1: [0.0; 4],
        },
        TrackTrail => ConcealmentParamsGpu {
            primary_color: color(material, id, "fresh_tint")?,
            secondary_color: color(material, id, "aged_tint")?,
            params0: [scalar(material, id, "age")?, 0.0, 0.0, 0.0],
            params1: [0.0; 4],
        },
    };
    Ok(params)
}

fn color(material: &ConcealmentMaterial, id: &str, name: &str) -> Result<[f32; 4], EngineError> {
    match material.values.get(name) {
        Some(ConcealmentParamValue::Color(value)) => Ok(*value),
        _ => Err(concealment_error(id, name, "expected color parameter")),
    }
}

fn scalar(material: &ConcealmentMaterial, id: &str, name: &str) -> Result<f32, EngineError> {
    match material.values.get(name) {
        Some(ConcealmentParamValue::Scalar(value)) => Ok(*value),
        _ => Err(concealment_error(id, name, "expected scalar parameter")),
    }
}
