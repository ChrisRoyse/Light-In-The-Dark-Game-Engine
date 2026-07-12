//! Concealment / detection VFX vocabulary for the stealth epic (#1627, #1597).
//!
//! Renderer-side ONLY: this module names every concealment visual state
//! ([`ConcealmentVfxState`]), maps each to a WGSL fragment entry + render
//! technique, and exposes a data-driven tweak-parameter model so gameplay
//! systems (#1599 state model, #1615 invis, #1616 duo-dimension, #1619 faerie
//! fire/fog, #1620 track) can drive the look later without touching shaders. It
//! deliberately contains no gameplay logic (no perception resolution, no break
//! tables) — only the presentation vocabulary, built the same way as the
//! stylized shader preset library.
//!
//! Every effect is designed against the min-spec player budget (#928): no
//! per-frame heap allocations, bounded overdraw, bounded extra passes, with a
//! documented per-effect cost estimate ([`cost`]).

use serde::{Deserialize, Serialize};

use crate::EngineError;

mod cost;
mod gallery;
mod gallery_gpu;
mod library;
mod params;
mod render_gpu;
mod render_gpu_image;
mod state;

pub const CONCEALMENT_EFFECTS_WGSL: &str = include_str!("concealment_effects.wgsl");

pub use cost::{CONCEALMENT_VFX_FRAME_BUDGET_US, ConcealmentCost, cost_for};
pub use gallery::{
    ConcealmentGalleryEntry, ConcealmentGalleryReadback, build_concealment_gallery_readback,
};
pub use gallery_gpu::{ConcealmentShaderGpuReadback, validate_concealment_shaders_gpu};
pub use library::{
    ConcealmentVfxLibrary, ConcealmentVfxPlan, build_concealment_vfx_library, concealment_bindings,
    variant_axes_for,
};
pub use params::{
    ConcealmentMaterial, ConcealmentParam, ConcealmentParamKind, default_material, parameters_for,
    validate_material,
};
pub use render_gpu::{
    ConcealmentGpuFrame, ConcealmentGpuStats, ConcealmentStateReadback,
    render_concealment_gallery_gpu, render_concealment_gallery_gpu_with_context,
    render_concealment_materials_gpu,
};
pub use render_gpu_image::{ConcealmentGpuImage, ConcealmentRegionMetrics};
pub use state::{CONCEALMENT_VFX_STATES, ConcealmentPass, ConcealmentVfxState};

/// A concealment tweak-parameter value. Mirrors the stylized value model so the
/// editor parameter UI can treat both libraries identically.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ConcealmentParamValue {
    Scalar(f32),
    Color([f32; 4]),
    Toggle(bool),
}

pub(crate) fn concealment_error(
    state: impl Into<String>,
    field: impl Into<String>,
    reason: impl Into<String>,
) -> EngineError {
    EngineError::ConcealmentVfxInvalidConfig {
        state: state.into(),
        field: field.into(),
        reason: reason.into(),
    }
}

pub(crate) fn invalid_concealment<T>(
    state: impl Into<String>,
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(concealment_error(state, field, reason))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod render_gpu_tests;
