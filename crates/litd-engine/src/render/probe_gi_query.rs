//! Runtime probe-grid query: the visibility-aware DDGI interpolant plus the stealth
//! light-level query and a half-resolution field evaluator.
//!
//! The gather follows the reference `sampleDDGI` (Majercik et al. 2019 / RTXGI-DDGI): for
//! the 8 probes of the cell containing the query point we combine a trilinear cage weight,
//! a smooth-backface term (only when a surface normal is supplied), and a moment-based
//! Chebyshev visibility term derived from the probe distance texture. The Chebyshev term
//! is what makes the field leak-resistant: a probe on the far side of a wall from the
//! query point is down-weighted because the query point sits beyond the mean occluder
//! distance the probe recorded in that direction.

use crate::math::Vec3;

use super::probe_gi_volume::ProbeGiVolume;
use super::{ProbeGiError, luminance};

/// Small self-occlusion floor so an all-zero weight set still yields a defined result
/// rather than a divide-by-zero.
const MIN_WEIGHT: f32 = 1.0e-4;

/// Sample the indirect irradiance arriving at `position` on a surface with unit `normal`.
/// Returns linear-RGB irradiance suitable for modulating a Lambertian albedo.
pub fn sample_irradiance(
    volume: &ProbeGiVolume,
    position: Vec3,
    normal: Vec3,
) -> Result<Vec3, ProbeGiError> {
    gather(volume, position, Some(normal))
}

/// Scalar stealth light level (Rec. 709 luminance of the direction-independent irradiance)
/// at `position`. This is the "how lit is this spot" query the stealth substrate (#1601)
/// consumes: higher means more exposed.
pub fn light_level_at(volume: &ProbeGiVolume, position: Vec3) -> Result<f32, ProbeGiError> {
    Ok(luminance(gather(volume, position, None)?))
}

/// Perceptual banding of a light level for stealth legality thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightLevelBand {
    Dark,
    Dim,
    Lit,
    Bright,
}

impl LightLevelBand {
    pub fn classify(light_level: f32) -> Self {
        if light_level < 0.02 {
            Self::Dark
        } else if light_level < 0.15 {
            Self::Dim
        } else if light_level < 0.6 {
            Self::Lit
        } else {
            Self::Bright
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Dim => "dim",
            Self::Lit => "lit",
            Self::Bright => "bright",
        }
    }
}

fn gather(
    volume: &ProbeGiVolume,
    position: Vec3,
    normal: Option<Vec3>,
) -> Result<Vec3, ProbeGiError> {
    let config = &volume.config;
    let min = config.grid_min();
    let spacing = config.spacing;
    let max = config.grid_max();

    // Bound the query to the lattice plus one cell of tolerance; beyond that the field is
    // undefined and we fail loud rather than extrapolate.
    let tol = spacing;
    if !position.is_finite() || position.cmplt(min - tol).any() || position.cmpgt(max + tol).any() {
        return Err(ProbeGiError::QueryOutOfBounds {
            position: position.to_array(),
            min: min.to_array(),
            max: max.to_array(),
        });
    }

    // Fractional grid coordinate of the query point, clamped into the lattice.
    let grid = ((position - min) / spacing).max(Vec3::ZERO).min(Vec3::new(
        (config.counts[0] - 1) as f32,
        (config.counts[1] - 1) as f32,
        (config.counts[2] - 1) as f32,
    ));
    let base = [
        base_coord(grid.x, config.counts[0]),
        base_coord(grid.y, config.counts[1]),
        base_coord(grid.z, config.counts[2]),
    ];
    let frac = Vec3::new(
        grid.x - base[0] as f32,
        grid.y - base[1] as f32,
        grid.z - base[2] as f32,
    );

    let mut sum = Vec3::ZERO;
    let mut sum_weight = 0.0_f32;

    for corner in 0..8u32 {
        let offset = [corner & 1, (corner >> 1) & 1, (corner >> 2) & 1];
        let coord = [
            (base[0] + offset[0]).min(config.counts[0] - 1),
            (base[1] + offset[1]).min(config.counts[1] - 1),
            (base[2] + offset[2]).min(config.counts[2] - 1),
        ];
        let probe_index = config.probe_index(coord[0], coord[1], coord[2]);
        let probe = volume.probe(probe_index);
        let probe_pos = config.probe_position(coord);

        // Trilinear cage weight.
        let mut weight = trilinear_axis(frac.x, offset[0])
            * trilinear_axis(frac.y, offset[1])
            * trilinear_axis(frac.z, offset[2]);

        let to_probe = probe_pos - position;
        let dist_to_probe = to_probe.length();
        let dir_to_probe = if dist_to_probe > 1.0e-6 {
            to_probe / dist_to_probe
        } else {
            Vec3::Y
        };

        // Smooth-backface term (only meaningful with a surface normal).
        if let Some(n) = normal {
            let t = (dir_to_probe.dot(n) + 1.0) * 0.5;
            weight *= t * t + 0.05;
        }

        // Moment-based Chebyshev visibility (variance shadow-map style).
        if dist_to_probe > 1.0e-6 {
            let moments = probe.sample_distance(volume.distance_resolution, -dir_to_probe);
            let mean = moments[0];
            if dist_to_probe > mean {
                let variance = (moments[1] - mean * mean).max(0.0);
                let d = dist_to_probe - mean;
                let chebyshev = variance / (variance + d * d);
                weight *= chebyshev.max(0.0).powi(3);
            }
        }

        weight = weight.max(MIN_WEIGHT * trilinear_axis(frac.x, offset[0]).max(0.0));
        if weight <= 0.0 {
            continue;
        }

        let irradiance = match normal {
            Some(n) => probe.sample_irradiance(volume.irradiance_resolution, n),
            None => probe.mean_irradiance(),
        };
        sum += irradiance * weight;
        sum_weight += weight;
    }

    if sum_weight <= 0.0 {
        return Ok(Vec3::ZERO);
    }
    Ok(sum / sum_weight)
}

#[inline]
fn base_coord(grid: f32, count: u32) -> u32 {
    if count <= 1 {
        return 0;
    }
    (grid.floor() as u32).min(count - 2)
}

#[inline]
fn trilinear_axis(frac: f32, offset: u32) -> f32 {
    if offset == 1 { frac } else { 1.0 - frac }
}

/// A rectangular slice of evaluated light levels on an axis-aligned plane, produced by the
/// half-resolution evaluator. `values` is row-major (`y * width + x`).
#[derive(Debug, Clone, PartialEq)]
pub struct LightFieldSlice {
    pub width: u32,
    pub height: u32,
    pub values: Vec<f32>,
}

impl LightFieldSlice {
    pub fn at(&self, x: u32, y: u32) -> f32 {
        self.values[(y * self.width + x) as usize]
    }
}

/// Evaluate the stealth light level on a `width x height` lattice spanning the world-space
/// rectangle `corner .. corner + span_u*u + span_v*v`, where `u`/`v` are unit axes.
///
/// Half-resolution evaluation (a DDGI performance tier and the natural resolution for the
/// stealth query grid) evaluates this at half `width`/`height` and calls
/// [`upsample_slice_2x`]; the coarse field is smooth, so the upsample is faithful.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_light_field_slice(
    volume: &ProbeGiVolume,
    corner: Vec3,
    u: Vec3,
    v: Vec3,
    span_u: f32,
    span_v: f32,
    width: u32,
    height: u32,
) -> Result<LightFieldSlice, ProbeGiError> {
    if width == 0 || height == 0 {
        return Err(ProbeGiError::InvalidConfig {
            field: "slice_dimensions".into(),
            reason: "width and height must be >= 1".into(),
        });
    }
    let mut values = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        let fv = if height > 1 {
            y as f32 / (height - 1) as f32
        } else {
            0.0
        };
        for x in 0..width {
            let fu = if width > 1 {
                x as f32 / (width - 1) as f32
            } else {
                0.0
            };
            let pos = corner + u * (fu * span_u) + v * (fv * span_v);
            values.push(light_level_at(volume, pos)?);
        }
    }
    Ok(LightFieldSlice {
        width,
        height,
        values,
    })
}

/// Bilinearly upsample a half-resolution slice to `(target_width, target_height)`.
pub fn upsample_slice_2x(
    half: &LightFieldSlice,
    target_width: u32,
    target_height: u32,
) -> LightFieldSlice {
    let mut values = Vec::with_capacity((target_width * target_height) as usize);
    for y in 0..target_height {
        let sy = if target_height > 1 {
            y as f32 / (target_height - 1) as f32 * (half.height - 1) as f32
        } else {
            0.0
        };
        let y0 = sy.floor() as u32;
        let y1 = (y0 + 1).min(half.height - 1);
        let ty = sy - y0 as f32;
        for x in 0..target_width {
            let sx = if target_width > 1 {
                x as f32 / (target_width - 1) as f32 * (half.width - 1) as f32
            } else {
                0.0
            };
            let x0 = sx.floor() as u32;
            let x1 = (x0 + 1).min(half.width - 1);
            let tx = sx - x0 as f32;
            let a = half.at(x0, y0);
            let b = half.at(x1, y0);
            let c = half.at(x0, y1);
            let d = half.at(x1, y1);
            let top = a + (b - a) * tx;
            let bot = c + (d - c) * tx;
            values.push(top + (bot - top) * ty);
        }
    }
    LightFieldSlice {
        width: target_width,
        height: target_height,
        values,
    }
}
