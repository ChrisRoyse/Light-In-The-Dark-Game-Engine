//! Baked probe-grid global illumination (DDGI-style irradiance + visibility volumes).
//!
//! This is the CPU/offline reference path for the engine's baked GI: a regular 3D grid
//! of probes, each storing an octahedrally-parameterised irradiance texture plus a
//! distance-moment (mean, mean-of-squares) texture used for a variance/Chebyshev
//! visibility test. The encoding and the visibility-aware interpolant follow Majercik,
//! Guertin, Nowrouzezahrai & McGuire, "Dynamic Diffuse Global Illumination with
//! Ray-Traced Irradiance Fields", JCGT 8(2), 2019 (`jcgt.org/published/0008/02/01/`),
//! and the octahedral sphere parameterisation of Cigolle et al. 2014
//! (`jcgt.org/published/0003/02/01/`). The runtime blend (trilinear cage weights,
//! smooth-backface term, moment-based Chebyshev visibility) mirrors the reference
//! `sampleDDGI` described in the DDGI algorithm notes and RTXGI-DDGI docs.
//!
//! Unlike production DDGI we do NOT trace rays every frame: the grid is baked once per
//! lighting state (see [`super::probe_gi_daynight`]) and frozen, then queried on the CPU.
//! The same grid doubles as the stealth light-level query (issue #1601): the
//! spherically-averaged irradiance at a world position is a directly usable "how lit is
//! this spot" value ([`super::probe_gi_query::light_level_at`]).

use crate::math::{Vec2, Vec3};

#[path = "probe_gi_bake.rs"]
mod probe_gi_bake;
#[path = "probe_gi_daynight.rs"]
mod probe_gi_daynight;
#[path = "probe_gi_query.rs"]
mod probe_gi_query;
#[path = "probe_gi_scene.rs"]
mod probe_gi_scene;
#[path = "probe_gi_volume.rs"]
mod probe_gi_volume;

pub use probe_gi_bake::{DEPTH_MOMENT_SHARPNESS, bake_probe_volume};
pub use probe_gi_daynight::{BakedGiStateSet, GiTimeOfDay};
pub use probe_gi_query::{
    LightFieldSlice, LightLevelBand, evaluate_light_field_slice, light_level_at, sample_irradiance,
    upsample_slice_2x,
};
pub use probe_gi_scene::{BakeScene, EmissiveBox, OccluderBox};
pub use probe_gi_volume::{Probe, ProbeGiVolume};

/// Octahedral irradiance texture resolution (texels per side). The DDGI paper uses 8x8
/// for the R11G11B10F irradiance atlas; we keep that.
pub const IRRADIANCE_RESOLUTION: u32 = 8;

/// Octahedral distance-moment texture resolution (texels per side). The DDGI paper uses
/// 16x16 for the RG16F distance atlas.
pub const DISTANCE_RESOLUTION: u32 = 16;

/// Rec. 709 luminance weights, used to collapse an irradiance triple into the scalar
/// light level consumed by the stealth substrate.
pub const LUMINANCE_WEIGHTS: Vec3 = Vec3::new(0.2126, 0.7152, 0.0722);

/// Scalar luminance of a linear-RGB irradiance value.
#[inline]
pub fn luminance(rgb: Vec3) -> f32 {
    rgb.dot(LUMINANCE_WEIGHTS)
}

/// Errors raised by the baked probe-grid GI subsystem. Every failure is loud and
/// structured; there are no silent fallbacks (engine doctrine).
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ProbeGiError {
    #[error("probe grid config field {field} is invalid: {reason}")]
    InvalidConfig { field: String, reason: String },
    #[error("probe bake scene is invalid: {reason}")]
    InvalidScene { reason: String },
    #[error("probe query position {position:?} is outside the baked grid bounds {min:?}..{max:?}")]
    QueryOutOfBounds {
        position: [f32; 3],
        min: [f32; 3],
        max: [f32; 3],
    },
    #[error("baked GI state {requested:?} is not present (available: {available})")]
    MissingState {
        requested: String,
        available: String,
    },
    #[error("probe volume readback mismatch: {reason}")]
    ReadbackMismatch { reason: String },
}

impl ProbeGiError {
    /// Stable machine-readable code for FSV readback assertions.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidConfig { .. } => "LITD-PROBE-GI-INVALID-CONFIG",
            Self::InvalidScene { .. } => "LITD-PROBE-GI-INVALID-SCENE",
            Self::QueryOutOfBounds { .. } => "LITD-PROBE-GI-QUERY-OUT-OF-BOUNDS",
            Self::MissingState { .. } => "LITD-PROBE-GI-MISSING-STATE",
            Self::ReadbackMismatch { .. } => "LITD-PROBE-GI-READBACK-MISMATCH",
        }
    }
}

pub(crate) fn invalid_config<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, ProbeGiError> {
    Err(ProbeGiError::InvalidConfig {
        field: field.into(),
        reason: reason.into(),
    })
}

/// Immutable description of the probe lattice: where the probes sit in world space and
/// how many bake rays each casts. The lattice is axis-aligned and uniform.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeGridConfig {
    /// Probe count along each axis (each must be >= 1).
    pub counts: [u32; 3],
    /// World-space position of probe (0, 0, 0).
    pub origin: Vec3,
    /// World-space distance between adjacent probes on each axis (each must be > 0).
    pub spacing: Vec3,
    /// Number of uniformly-distributed rays cast per probe during the bake (must be > 0).
    pub rays_per_probe: u32,
}

impl ProbeGridConfig {
    pub fn new(counts: [u32; 3], origin: Vec3, spacing: Vec3, rays_per_probe: u32) -> Self {
        Self {
            counts,
            origin,
            spacing,
            rays_per_probe,
        }
    }

    pub fn validate(&self) -> Result<(), ProbeGiError> {
        for (axis, &count) in self.counts.iter().enumerate() {
            if count == 0 {
                return invalid_config(
                    format!("counts[{axis}]"),
                    "each probe-axis count must be at least 1",
                );
            }
        }
        if !self.origin.is_finite() {
            return invalid_config("origin", "must be finite");
        }
        if !self.spacing.is_finite()
            || self.spacing.x <= 0.0
            || self.spacing.y <= 0.0
            || self.spacing.z <= 0.0
        {
            return invalid_config("spacing", "each axis spacing must be finite and > 0");
        }
        if self.rays_per_probe == 0 {
            return invalid_config("rays_per_probe", "must be at least 1");
        }
        self.probe_count_checked()?;
        Ok(())
    }

    fn probe_count_checked(&self) -> Result<usize, ProbeGiError> {
        let xy = self.counts[0].checked_mul(self.counts[1]).ok_or_else(|| {
            ProbeGiError::InvalidConfig {
                field: "counts".into(),
                reason: "x*y probe count overflowed".into(),
            }
        })?;
        let xyz = xy
            .checked_mul(self.counts[2])
            .ok_or_else(|| ProbeGiError::InvalidConfig {
                field: "counts".into(),
                reason: "x*y*z probe count overflowed".into(),
            })?;
        Ok(xyz as usize)
    }

    /// Total probe count (product of the per-axis counts).
    pub fn probe_count(&self) -> usize {
        (self.counts[0] as usize) * (self.counts[1] as usize) * (self.counts[2] as usize)
    }

    /// Linear probe index for grid coordinates, x-fastest then y then z.
    pub fn probe_index(&self, x: u32, y: u32, z: u32) -> usize {
        let (cx, cy) = (self.counts[0] as usize, self.counts[1] as usize);
        (z as usize) * cx * cy + (y as usize) * cx + (x as usize)
    }

    /// Grid coordinates for a linear probe index.
    pub fn probe_coords(&self, index: usize) -> [u32; 3] {
        let (cx, cy) = (self.counts[0] as usize, self.counts[1] as usize);
        let z = index / (cx * cy);
        let rem = index % (cx * cy);
        let y = rem / cx;
        let x = rem % cx;
        [x as u32, y as u32, z as u32]
    }

    /// World-space position of a probe at the given grid coordinates.
    pub fn probe_position(&self, coord: [u32; 3]) -> Vec3 {
        self.origin + self.spacing * Vec3::new(coord[0] as f32, coord[1] as f32, coord[2] as f32)
    }

    /// Inclusive world-space minimum corner of the probe lattice.
    pub fn grid_min(&self) -> Vec3 {
        self.origin
    }

    /// Inclusive world-space maximum corner of the probe lattice (position of the
    /// last probe on each axis).
    pub fn grid_max(&self) -> Vec3 {
        self.probe_position([self.counts[0] - 1, self.counts[1] - 1, self.counts[2] - 1])
    }
}

/// Octahedral encoding of a unit direction into the `[-1, 1]^2` square
/// (Cigolle et al. 2014, as used by DDGI).
#[inline]
pub fn oct_encode(dir: Vec3) -> Vec2 {
    let n = dir / (dir.x.abs() + dir.y.abs() + dir.z.abs());
    if n.z >= 0.0 {
        Vec2::new(n.x, n.y)
    } else {
        Vec2::new(
            (1.0 - n.y.abs()) * sign_nonzero(n.x),
            (1.0 - n.x.abs()) * sign_nonzero(n.y),
        )
    }
}

/// Inverse of [`oct_encode`]: maps a point of the `[-1, 1]^2` square back to a unit
/// direction.
#[inline]
pub fn oct_decode(e: Vec2) -> Vec3 {
    let mut v = Vec3::new(e.x, e.y, 1.0 - e.x.abs() - e.y.abs());
    if v.z < 0.0 {
        let x = (1.0 - e.y.abs()) * sign_nonzero(e.x);
        let y = (1.0 - e.x.abs()) * sign_nonzero(e.y);
        v.x = x;
        v.y = y;
    }
    v.normalize()
}

/// Direction represented by the centre of octahedral texel `(tx, ty)` in a
/// `resolution x resolution` texture.
#[inline]
pub fn texel_direction(resolution: u32, tx: u32, ty: u32) -> Vec3 {
    let inv = 1.0 / resolution as f32;
    let u = (tx as f32 + 0.5) * inv;
    let v = (ty as f32 + 0.5) * inv;
    oct_decode(Vec2::new(u * 2.0 - 1.0, v * 2.0 - 1.0))
}

/// Nearest octahedral texel index `(tx, ty)` for a direction in a
/// `resolution x resolution` texture.
#[inline]
pub fn direction_texel(resolution: u32, dir: Vec3) -> (u32, u32) {
    let e = oct_encode(dir);
    let u = (e.x * 0.5 + 0.5).clamp(0.0, 0.999_999);
    let v = (e.y * 0.5 + 0.5).clamp(0.0, 0.999_999);
    let tx = (u * resolution as f32) as u32;
    let ty = (v * resolution as f32) as u32;
    (tx.min(resolution - 1), ty.min(resolution - 1))
}

#[inline]
fn sign_nonzero(value: f32) -> f32 {
    if value >= 0.0 { 1.0 } else { -1.0 }
}

#[cfg(test)]
#[path = "probe_gi_tests.rs"]
mod tests;
