//! FSR2/3-class temporal reproject-and-accumulate.
//!
//! Native reference for the temporal stage that turns EASU spatial output plus
//! a reprojected history into a stable, ghost-free frame. Follows the GPUOpen
//! FSR2 technique (GDC 2022/2023 "Temporal Upscaling"): jitter-cancelled motion
//! vectors, 3x3 motion dilation, reverse reprojection of history, and history
//! rectification by clamping to a YCoCg neighbourhood box built from the current
//! frame. Mirrored by `litd_fsr_reproject` / `litd_fsr_ycocg_*` in the WGSL.

use crate::{EngineError, math::Vec2};

use super::fsr_upscale_image::FsrImage;

/// A per-pixel screen-space motion field in UV units. `vectors[i]` is the
/// displacement that maps the current pixel back to its previous-frame UV, i.e.
/// `history_uv = current_uv + vector` (jitter already cancelled).
#[derive(Debug, Clone, PartialEq)]
pub struct MotionField {
    width: u32,
    height: u32,
    vectors: Vec<[f32; 2]>,
}

impl MotionField {
    pub fn new(width: u32, height: u32, vectors: Vec<[f32; 2]>) -> Result<Self, EngineError> {
        if width == 0 || height == 0 {
            return invalid("motion.dims", "width and height must be non-zero");
        }
        let expected = width as usize * height as usize;
        if vectors.len() != expected {
            return invalid(
                "motion.vectors",
                format!("expected {expected} vectors, got {}", vectors.len()),
            );
        }
        if vectors
            .iter()
            .flatten()
            .any(|component| !component.is_finite())
        {
            return invalid("motion.vectors", "components must be finite");
        }
        Ok(Self {
            width,
            height,
            vectors,
        })
    }

    pub fn load(&self, x: i32, y: i32) -> [f32; 2] {
        let cx = x.clamp(0, self.width as i32 - 1) as usize;
        let cy = y.clamp(0, self.height as i32 - 1) as usize;
        self.vectors[cy * self.width as usize + cx]
    }
}

/// Convert an NDC position (`-1..1`, y up) to a UV coordinate (`0..1`, y down).
fn ndc_to_uv(ndc: Vec2) -> Vec2 {
    Vec2::new(ndc.x * 0.5 + 0.5, -ndc.y * 0.5 + 0.5)
}

/// Object-space motion vector for a dynamic instance: project a world point
/// with the previous and current view-projection matrices and return the UV
/// displacement `previous_uv - current_uv` (FSR reverse-reprojection form).
pub fn object_motion_vector(
    world_point: crate::math::Vec3,
    prev_view_proj: crate::math::Mat4,
    cur_view_proj: crate::math::Mat4,
) -> Result<Vec2, EngineError> {
    let point = world_point.extend(1.0);
    let prev_clip = prev_view_proj * point;
    let cur_clip = cur_view_proj * point;
    if prev_clip.w.abs() <= f32::EPSILON || cur_clip.w.abs() <= f32::EPSILON {
        return invalid(
            "motion.clip_w",
            "clip-space w must be non-zero (point not on eye)",
        );
    }
    let prev_uv = ndc_to_uv(Vec2::new(
        prev_clip.x / prev_clip.w,
        prev_clip.y / prev_clip.w,
    ));
    let cur_uv = ndc_to_uv(Vec2::new(cur_clip.x / cur_clip.w, cur_clip.y / cur_clip.w));
    let mv = prev_uv - cur_uv;
    if !mv.is_finite() {
        return invalid("motion.result", "motion vector is not finite");
    }
    Ok(mv)
}

/// Skinned-mesh motion vector: skin a bind-pose vertex with the previous and
/// current joint palettes, then project both through the matching
/// view-projection. Without a distinct previous pose a rigged mover ghosts, so
/// this is the skinned equivalent of `object_motion_vector`.
// A skinned motion vector inherently needs both poses (bind vertex, joints,
// weights), both joint palettes, and both view-projections -- there is no
// smaller faithful signature, so the arity lint does not apply here.
#[allow(clippy::too_many_arguments)]
pub fn skinned_motion_vector(
    bind_position: crate::math::Vec3,
    joints: [usize; 4],
    weights: [f32; 4],
    prev_palette: &[crate::math::Mat4],
    cur_palette: &[crate::math::Mat4],
    prev_view_proj: crate::math::Mat4,
    cur_view_proj: crate::math::Mat4,
) -> Result<Vec2, EngineError> {
    let prev_world = skin_point(bind_position, joints, weights, prev_palette)?;
    let cur_world = skin_point(bind_position, joints, weights, cur_palette)?;
    let prev_clip = prev_view_proj * prev_world.extend(1.0);
    let cur_clip = cur_view_proj * cur_world.extend(1.0);
    if prev_clip.w.abs() <= f32::EPSILON || cur_clip.w.abs() <= f32::EPSILON {
        return invalid(
            "motion.clip_w",
            "clip-space w must be non-zero (point not on eye)",
        );
    }
    let prev_uv = ndc_to_uv(Vec2::new(
        prev_clip.x / prev_clip.w,
        prev_clip.y / prev_clip.w,
    ));
    let cur_uv = ndc_to_uv(Vec2::new(cur_clip.x / cur_clip.w, cur_clip.y / cur_clip.w));
    Ok(prev_uv - cur_uv)
}

fn skin_point(
    position: crate::math::Vec3,
    joints: [usize; 4],
    weights: [f32; 4],
    palette: &[crate::math::Mat4],
) -> Result<crate::math::Vec3, EngineError> {
    let total: f32 = weights.iter().sum();
    if total <= f32::EPSILON {
        return invalid("skin.weights", "joint weights must sum to a positive value");
    }
    let mut acc = crate::math::Vec4::ZERO;
    let homogeneous = position.extend(1.0);
    for slot in 0..4 {
        let joint = joints[slot];
        if joint >= palette.len() {
            return invalid("skin.joint", "joint index out of palette range");
        }
        let w = weights[slot] / total;
        acc += (palette[joint] * homogeneous) * w;
    }
    Ok(acc.truncate())
}

/// Settings for the reproject-and-accumulate stage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TemporalSettings {
    /// History feedback weight on a static, well-correlated pixel (`0..1`).
    pub feedback: f32,
    /// Per-frame reactivity that reduces history influence (`0..1`).
    pub reactive: f32,
}

impl Default for TemporalSettings {
    fn default() -> Self {
        Self {
            feedback: 0.9,
            reactive: 0.0,
        }
    }
}

fn rgb_to_ycocg(c: [f32; 3]) -> [f32; 3] {
    let y = 0.25 * c[0] + 0.5 * c[1] + 0.25 * c[2];
    let co = 0.5 * c[0] - 0.5 * c[2];
    let cg = -0.25 * c[0] + 0.5 * c[1] - 0.25 * c[2];
    [y, co, cg]
}

fn ycocg_to_rgb(c: [f32; 3]) -> [f32; 3] {
    let tmp = c[0] - c[2];
    let r = tmp + c[1];
    let g = c[0] + c[2];
    let b = tmp - c[1];
    [r.max(0.0), g.max(0.0), b.max(0.0)]
}

/// Reproject the history through the motion field and accumulate against the
/// current (spatially upscaled) frame, rectifying history to a YCoCg box built
/// from the current 3x3 neighbourhood. Disoccluded pixels (history reprojecting
/// off-screen) fall back to the current frame.
pub fn reproject_accumulate(
    current: &FsrImage,
    history: &FsrImage,
    motion: &MotionField,
    settings: TemporalSettings,
) -> Result<FsrImage, EngineError> {
    if current.width() != history.width() || current.height() != history.height() {
        return invalid(
            "temporal.dims",
            "current and history must share display resolution",
        );
    }
    if current.width() != motion.width || current.height() != motion.height {
        return invalid(
            "temporal.motion_dims",
            "motion field must match display resolution",
        );
    }
    if !settings.feedback.is_finite() || !(0.0..=1.0).contains(&settings.feedback) {
        return invalid("temporal.feedback", "must be finite and inside 0..=1");
    }
    if !settings.reactive.is_finite() || !(0.0..=1.0).contains(&settings.reactive) {
        return invalid("temporal.reactive", "must be finite and inside 0..=1");
    }

    let w = current.width();
    let h = current.height();
    let mut pixels = vec![[0.0f32; 3]; w as usize * h as usize];
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let cur = current.load(x, y);
            let uv = Vec2::new((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
            let mv = motion.load(x, y);
            let huv = Vec2::new(uv.x + mv[0], uv.y + mv[1]);
            let disoccluded = huv.x < 0.0 || huv.x > 1.0 || huv.y < 0.0 || huv.y > 1.0;

            let resolved = if disoccluded {
                cur
            } else {
                let hist = history.sample_bilinear(huv.x * w as f32 - 0.5, huv.y * h as f32 - 0.5);
                let hist_clamped = rectify(current, x, y, hist);
                let weight = settings.feedback * (1.0 - settings.reactive);
                lerp3(cur, hist_clamped, weight)
            };
            pixels[y as usize * w as usize + x as usize] = [
                resolved[0].max(0.0),
                resolved[1].max(0.0),
                resolved[2].max(0.0),
            ];
        }
    }
    FsrImage::new(w, h, pixels)
}

/// Clamp `history` to the YCoCg bounding box of the current 3x3 neighbourhood.
fn rectify(current: &FsrImage, x: i32, y: i32, history: [f32; 3]) -> [f32; 3] {
    let mut min_box = [f32::INFINITY; 3];
    let mut max_box = [f32::NEG_INFINITY; 3];
    for dy in -1..=1 {
        for dx in -1..=1 {
            let s = rgb_to_ycocg(current.load(x + dx, y + dy));
            for ch in 0..3 {
                min_box[ch] = min_box[ch].min(s[ch]);
                max_box[ch] = max_box[ch].max(s[ch]);
            }
        }
    }
    let mut hy = rgb_to_ycocg(history);
    for ch in 0..3 {
        hy[ch] = hy[ch].clamp(min_box[ch], max_box[ch]);
    }
    ycocg_to_rgb(hy)
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn invalid<T>(field: impl Into<String>, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(EngineError::FsrUpscaleInvalidConfig {
        field: field.into(),
        reason: reason.into(),
    })
}
