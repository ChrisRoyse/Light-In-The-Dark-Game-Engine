//! FSR 3.1-class temporal upscaler (native WGSL implementation).
//!
//! Renders internally at a reduced resolution and reconstructs the display
//! resolution by combining edge-adaptive spatial upsampling (EASU), FSR2-class
//! temporal reproject-and-accumulate over the existing motion-vector / Halton
//! jitter pipeline, and robust contrast-adaptive sharpening (RCAS). At a 1:1
//! ratio it degrades to temporal anti-aliasing.
//!
//! Why native rather than the `wgpu-ffx` binding: `wgpu-ffx` (MIT, free) targets
//! wgpu 29 while this engine is on wgpu 27, is documented "early / experimental"
//! (GenerateReactive unimplemented), and requires an external VulkanSDK `glslc`
//! plus a pre-compiled SPIR-V blob crate to build its shaders. That fails the
//! in-tree pure-wgpu constraint, so the documented FSR/TAAU algorithm is
//! implemented natively here (ffx_fsr1.h EASU+RCAS, GPUOpen FSR2 temporal).
//!
//! Sources:
//! - AMD FidelityFX FSR1 `ffx_fsr1.h` (GPUOpen, MIT) -- EASU + RCAS.
//! - GPUOpen "GDC 2023 Temporal Upscaling" + FSR2/3 SDK manual -- temporal
//!   reconstruct/dilate, reproject/accumulate, history color rectification.

use serde::{Deserialize, Serialize};

use crate::EngineError;

#[path = "fsr_upscale_easu.rs"]
mod fsr_upscale_easu;
#[path = "fsr_upscale_image.rs"]
mod fsr_upscale_image;
#[path = "fsr_upscale_rcas.rs"]
mod fsr_upscale_rcas;
#[path = "fsr_upscale_temporal.rs"]
mod fsr_upscale_temporal;

pub use fsr_upscale_image::{FsrImage, psnr, ssim};
pub use fsr_upscale_temporal::{
    MotionField, TemporalSettings, object_motion_vector, reproject_accumulate,
    skinned_motion_vector,
};

/// WGSL mirror of the CPU reference pipeline (asserted present in FSV).
pub const FSR_UPSCALE_WGSL: &str = include_str!("fsr_upscale.wgsl");

#[cfg(test)]
#[path = "fsr_upscale_tests.rs"]
mod fsr_upscale_tests;

/// Quality tier selecting the internal render scale, matching the published
/// FSR upscale ratios.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FsrQualityMode {
    /// 1.0x -- render at display resolution; FSR acts as pure TAA. Default until
    /// FSV proves an upscaled tier at target quality (per issue #1741).
    Native,
    /// 1.5x per-axis (Quality preset).
    Quality,
    /// 1.7x per-axis (Balanced preset).
    Balanced,
    /// 2.0x per-axis (Performance preset).
    Performance,
}

impl FsrQualityMode {
    /// Per-axis upsample ratio (display / render).
    pub fn scale(self) -> f32 {
        match self {
            FsrQualityMode::Native => 1.0,
            FsrQualityMode::Quality => 1.5,
            FsrQualityMode::Balanced => 1.7,
            FsrQualityMode::Performance => 2.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FsrQualityMode::Native => "native",
            FsrQualityMode::Quality => "quality",
            FsrQualityMode::Balanced => "balanced",
            FsrQualityMode::Performance => "performance",
        }
    }

    /// Internal render resolution for a display resolution under this tier.
    pub fn render_resolution(self, display_w: u32, display_h: u32) -> (u32, u32) {
        let scale = self.scale();
        let w = ((display_w as f32 / scale).round() as u32).max(1);
        let h = ((display_h as f32 / scale).round() as u32).max(1);
        (w, h)
    }

    /// FSR jitter phase count: `8 * ceil(scale^2)`, the sequence length over
    /// which the Halton pattern covers every reconstructed sample.
    pub fn jitter_phase_count(self) -> u32 {
        let scale = self.scale();
        (8.0 * (scale * scale)).ceil() as u32
    }
}

/// Full FSR upscaler settings.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FsrSettings {
    pub quality: FsrQualityMode,
    /// RCAS sharpening strength (`0..1`; 0 disables the pass).
    pub sharpness: f32,
    /// History feedback on a static pixel (`0..1`).
    pub feedback: f32,
    /// Per-frame reactivity reducing history influence (`0..1`).
    pub reactive: f32,
}

impl Default for FsrSettings {
    fn default() -> Self {
        Self {
            quality: FsrQualityMode::Native,
            sharpness: 0.2,
            feedback: 0.9,
            reactive: 0.0,
        }
    }
}

impl FsrSettings {
    pub fn temporal(&self) -> TemporalSettings {
        TemporalSettings {
            feedback: self.feedback,
            reactive: self.reactive,
        }
    }

    pub fn validate(&self) -> Result<(), EngineError> {
        if !self.sharpness.is_finite() || !(0.0..=1.0).contains(&self.sharpness) {
            return invalid("fsr.sharpness", "must be finite and inside 0..=1");
        }
        if !self.feedback.is_finite() || !(0.0..=1.0).contains(&self.feedback) {
            return invalid("fsr.feedback", "must be finite and inside 0..=1");
        }
        if !self.reactive.is_finite() || !(0.0..=1.0).contains(&self.reactive) {
            return invalid("fsr.reactive", "must be finite and inside 0..=1");
        }
        Ok(())
    }
}

/// One stage of the FSR post chain (executed ahead of tonemap, in linear HDR).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsrPass {
    Easu,
    Temporal,
    Rcas,
}

/// Resolved plan for a display target under a set of settings.
#[derive(Debug, Clone, PartialEq)]
pub struct FsrPlan {
    pub settings: FsrSettings,
    pub display_width: u32,
    pub display_height: u32,
    pub render_width: u32,
    pub render_height: u32,
    pub jitter_phase_count: u32,
    pub passes: Vec<FsrPass>,
}

impl FsrPlan {
    /// Display / render pixel ratio -- the internal-shading workload reduction
    /// that yields the GPU frame-time headroom (2.25x at 720p->1080p).
    pub fn gpu_pixel_ratio(&self) -> f32 {
        let display = self.display_width as f32 * self.display_height as f32;
        let render = self.render_width as f32 * self.render_height as f32;
        display / render.max(1.0)
    }
}

/// Build the FSR plan for a display resolution and settings.
pub fn build_fsr_plan(
    settings: FsrSettings,
    display_width: u32,
    display_height: u32,
) -> Result<FsrPlan, EngineError> {
    settings.validate()?;
    if display_width == 0 || display_height == 0 {
        return invalid("fsr.display", "display width and height must be non-zero");
    }
    let (render_width, render_height) = settings
        .quality
        .render_resolution(display_width, display_height);
    let mut passes = Vec::new();
    if render_width < display_width || render_height < display_height {
        passes.push(FsrPass::Easu);
    }
    passes.push(FsrPass::Temporal);
    if settings.sharpness > 0.0 {
        passes.push(FsrPass::Rcas);
    }
    Ok(FsrPlan {
        settings,
        display_width,
        display_height,
        render_width,
        render_height,
        jitter_phase_count: settings.quality.jitter_phase_count(),
        passes,
    })
}

/// Halton radical-inverse (matching the existing screen-space jitter sequence).
fn halton(mut index: u32, base: u32) -> f32 {
    let mut result = 0.0;
    let mut fraction = 1.0 / base as f32;
    while index > 0 {
        result += (index % base) as f32 * fraction;
        index /= base;
        fraction /= base as f32;
    }
    result
}

/// FSR camera jitter offset for a frame, in render-pixel units (`-0.5..0.5`),
/// from the Halton(2,3) sequence over `phase_count` phases.
pub fn jitter_offset(frame_index: u64, phase_count: u32) -> Result<[f32; 2], EngineError> {
    if phase_count == 0 {
        return invalid("fsr.phase_count", "jitter phase count must be non-zero");
    }
    let sample = (frame_index % phase_count as u64) as u32 + 1;
    Ok([halton(sample, 2) - 0.5, halton(sample, 3) - 0.5])
}

/// Result of a full FSR upscale.
#[derive(Debug, Clone, PartialEq)]
pub struct FsrFrame {
    pub image: FsrImage,
    pub plan: FsrPlan,
}

/// Reconstruct a display-resolution frame from a render-resolution color image.
///
/// Pipeline (linear HDR, ahead of tonemap): EASU spatial upsample -> FSR2-class
/// temporal reproject/accumulate over `history` via `motion` -> RCAS sharpen.
/// On the first frame pass `history = None`.
pub fn upscale_frame(
    settings: FsrSettings,
    display_width: u32,
    display_height: u32,
    render_color: &FsrImage,
    history: Option<&FsrImage>,
    motion: &MotionField,
) -> Result<FsrFrame, EngineError> {
    let plan = build_fsr_plan(settings, display_width, display_height)?;
    if render_color.width() != plan.render_width || render_color.height() != plan.render_height {
        return invalid(
            "fsr.render_color",
            "render color must match the tier render resolution",
        );
    }

    // EASU spatial reconstruction to display resolution (identity at 1:1).
    let upscaled =
        if render_color.width() == display_width && render_color.height() == display_height {
            render_color.clone()
        } else {
            fsr_upscale_easu::easu_upscale(render_color, display_width, display_height)
        };

    // FSR2-class temporal accumulation against reprojected history.
    let accumulated = match history {
        Some(hist) => fsr_upscale_temporal::reproject_accumulate(
            &upscaled,
            hist,
            motion,
            settings.temporal(),
        )?,
        None => upscaled,
    };

    // RCAS sharpening on the accumulated output.
    let image = if settings.sharpness > 0.0 {
        fsr_upscale_rcas::rcas_sharpen(&accumulated, settings.sharpness)
    } else {
        accumulated
    };

    Ok(FsrFrame { image, plan })
}

fn invalid<T>(field: impl Into<String>, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(EngineError::FsrUpscaleInvalidConfig {
        field: field.into(),
        reason: reason.into(),
    })
}
