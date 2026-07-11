//! SDF-atlas build helpers extracted from `font.rs` for the #1466 / #800 sec.6 <500-line doctrine.
//!
//! Rasterize-to-SDF cell packing, request validation, deterministic glyph ordering, the
//! UiRenderInvalidConfig error constructors, and the FNV-1a hashing primitives. `FontAtlas`,
//! `build_sdf_font_atlas`, and `verify_font_atlas_integrity` stay in `font`; these are the
//! crate-private (`pub(super)`) helpers it calls, brought back into `font` via `use font_build::*`.

use std::collections::BTreeSet;

use fontdue::Metrics;
use litd_hash::Fnv1a64;

use super::FontAtlasBuildRequest;
use crate::EngineError;
use crate::render::font_sdf;

pub(super) fn raster_to_sdf_cell(
    request: &FontAtlasBuildRequest,
    ch: char,
    metrics: Metrics,
    bitmap: &[u8],
) -> Result<Vec<u8>, EngineError> {
    let cell = request.cell_px as usize;
    let spread = request.spread_px as usize;
    let available = cell.checked_sub(spread * 2).ok_or_else(|| {
        invalid_ui_error(
            "font_atlas.spread_px",
            "spread leaves no drawable cell area",
        )
    })?;
    if metrics.width > available || metrics.height > available {
        return invalid_ui(
            format!("font.glyph.U+{:04X}", ch as u32),
            "rasterized glyph exceeds cell_px minus spread_px padding",
        );
    }
    if bitmap.len() != metrics.width * metrics.height {
        return invalid_ui(
            "font.glyph.bitmap",
            "bitmap length must match glyph metrics",
        );
    }
    let mut coverage = vec![0_u8; cell * cell];
    let offset_x = spread + (available - metrics.width) / 2;
    let offset_y = spread + (available - metrics.height) / 2;
    for y in 0..metrics.height {
        for x in 0..metrics.width {
            coverage[(offset_y + y) * cell + offset_x + x] = bitmap[y * metrics.width + x];
        }
    }
    Ok(font_sdf::sdf_from_coverage(
        &coverage,
        cell,
        cell,
        request.spread_px as f32,
    ))
}

pub(super) fn validate_request(request: &FontAtlasBuildRequest) -> Result<(), EngineError> {
    if request.font_path.as_os_str().is_empty() {
        return invalid_ui("font.path", "font path must be non-empty");
    }
    if request.glyphs.is_empty() {
        return invalid_ui("font.glyphs", "at least one glyph must be requested");
    }
    if !request.font_px.is_finite()
        || request.font_px <= 0.0
        || request.cell_px == 0
        || request.columns == 0
        || request.spread_px == 0
        || request.spread_px.saturating_mul(2) >= request.cell_px
    {
        return invalid_ui(
            "font_atlas.request",
            "font_px, cell_px, spread_px, and columns must be positive and bounded",
        );
    }
    Ok(())
}

pub(super) fn sorted_unique_glyphs(
    request: &FontAtlasBuildRequest,
) -> Result<Vec<char>, EngineError> {
    let glyphs = request.glyphs.iter().copied().collect::<BTreeSet<_>>();
    if glyphs.len() > u32::MAX as usize {
        return invalid_ui("font.glyphs", "glyph count exceeds u32 atlas indexing");
    }
    Ok(glyphs.into_iter().collect())
}

pub(super) fn invalid_ui<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(invalid_ui_error(field, reason))
}

pub(super) fn invalid_ui_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: field.into(),
        reason: reason.into(),
    }
}

pub(super) fn update_str(hasher: &mut Fnv1a64, value: &str) {
    hasher.update_u64_le(value.len() as u64);
    hasher.update(value.as_bytes());
}

pub(super) fn hash_f32(hasher: &mut Fnv1a64, value: f32) {
    hasher.update_u64_le(u64::from(value.to_bits()));
}
