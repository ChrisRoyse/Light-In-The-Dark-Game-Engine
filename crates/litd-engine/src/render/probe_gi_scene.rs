//! Bake-time scene description and single-bounce ray tracing for probe GI.
//!
//! The bake scene is intentionally analytic: axis-aligned emissive boxes (area lights)
//! and axis-aligned occluder boxes (walls/floors that block light). A bake ray returns
//! the radiance seen along it and the distance to the nearest surface. This is enough to
//! encode direct irradiance and the visibility moments that make the runtime query
//! leak-resistant; a known analytic scene also gives an exact FSV oracle.

use crate::math::{Aabb, Vec3};

use super::ProbeGiError;

/// An axis-aligned box that emits constant radiance from every face.
#[derive(Debug, Clone, PartialEq)]
pub struct EmissiveBox {
    pub bounds: Aabb,
    /// Emitted radiance (linear RGB); already folded colour * intensity.
    pub emission: Vec3,
}

impl EmissiveBox {
    pub fn new(bounds: Aabb, emission: Vec3) -> Self {
        Self { bounds, emission }
    }
}

/// An axis-aligned box that blocks light (a wall, floor, or pillar). Occluders are black
/// for the single-bounce direct term.
#[derive(Debug, Clone, PartialEq)]
pub struct OccluderBox {
    pub bounds: Aabb,
}

impl OccluderBox {
    pub fn new(bounds: Aabb) -> Self {
        Self { bounds }
    }
}

/// A bake scene: emitters, occluders, and a uniform sky radiance for rays that escape all
/// geometry. An enclosed room uses `sky = ZERO`.
#[derive(Debug, Clone, PartialEq)]
pub struct BakeScene {
    pub emitters: Vec<EmissiveBox>,
    pub occluders: Vec<OccluderBox>,
    /// Radiance returned for a ray that hits nothing (ambient sky). ZERO for a sealed room.
    pub sky: Vec3,
    /// Distance recorded for a ray that hits nothing. Also the far clip for tracing.
    pub max_trace_distance: f32,
}

impl BakeScene {
    pub fn new(
        emitters: Vec<EmissiveBox>,
        occluders: Vec<OccluderBox>,
        sky: Vec3,
        max_trace_distance: f32,
    ) -> Self {
        Self {
            emitters,
            occluders,
            sky,
            max_trace_distance,
        }
    }

    /// A sealed room: no sky contribution, finite far clip.
    pub fn sealed_room(
        emitters: Vec<EmissiveBox>,
        occluders: Vec<OccluderBox>,
        max_trace_distance: f32,
    ) -> Self {
        Self::new(emitters, occluders, Vec3::ZERO, max_trace_distance)
    }

    pub fn validate(&self) -> Result<(), ProbeGiError> {
        if !self.sky.is_finite() || self.sky.min_element() < 0.0 {
            return Err(ProbeGiError::InvalidScene {
                reason: "sky radiance must be finite and non-negative".into(),
            });
        }
        if !self.max_trace_distance.is_finite() || self.max_trace_distance <= 0.0 {
            return Err(ProbeGiError::InvalidScene {
                reason: "max_trace_distance must be finite and > 0".into(),
            });
        }
        for (index, emitter) in self.emitters.iter().enumerate() {
            if !emitter.emission.is_finite() || emitter.emission.min_element() < 0.0 {
                return Err(ProbeGiError::InvalidScene {
                    reason: format!("emitters[{index}].emission must be finite and non-negative"),
                });
            }
            validate_box(emitter.bounds, "emitters", index)?;
        }
        for (index, occluder) in self.occluders.iter().enumerate() {
            validate_box(occluder.bounds, "occluders", index)?;
        }
        Ok(())
    }

    /// Trace a bake ray from `origin` in unit direction `dir`. Returns the radiance seen
    /// (emitter emission, or sky) and the distance to the nearest surface (emitter or
    /// occluder), clamped to `max_trace_distance`.
    pub fn trace(&self, origin: Vec3, dir: Vec3) -> (Vec3, f32) {
        let mut best_t = self.max_trace_distance;
        let mut radiance = self.sky;
        let mut hit_surface = false;

        for emitter in &self.emitters {
            if let Some(t) = ray_aabb(origin, dir, emitter.bounds, self.max_trace_distance)
                .filter(|&t| t < best_t)
            {
                best_t = t;
                radiance = emitter.emission;
                hit_surface = true;
            }
        }
        for occluder in &self.occluders {
            if let Some(t) = ray_aabb(origin, dir, occluder.bounds, self.max_trace_distance)
                .filter(|&t| t < best_t)
            {
                best_t = t;
                radiance = Vec3::ZERO;
                hit_surface = true;
            }
        }

        let distance = if hit_surface {
            best_t
        } else {
            self.max_trace_distance
        };
        (radiance, distance)
    }
}

fn validate_box(bounds: Aabb, field: &str, index: usize) -> Result<(), ProbeGiError> {
    if !bounds.min.is_finite() || !bounds.max.is_finite() {
        return Err(ProbeGiError::InvalidScene {
            reason: format!("{field}[{index}] bounds must be finite"),
        });
    }
    if bounds.min.x > bounds.max.x || bounds.min.y > bounds.max.y || bounds.min.z > bounds.max.z {
        return Err(ProbeGiError::InvalidScene {
            reason: format!("{field}[{index}] bounds min must be <= max"),
        });
    }
    Ok(())
}

/// Slab ray/AABB intersection. Returns the nearest positive entry distance (or, if the
/// origin is inside the box, the exit distance) within `max_t`, else `None`.
fn ray_aabb(origin: Vec3, dir: Vec3, bounds: Aabb, max_t: f32) -> Option<f32> {
    const EPS: f32 = 1.0e-5;
    let mut t_min = 0.0_f32;
    let mut t_max = max_t;
    let o = origin.to_array();
    let d = dir.to_array();
    let lo = bounds.min.to_array();
    let hi = bounds.max.to_array();
    for axis in 0..3 {
        if d[axis].abs() < EPS {
            // Ray parallel to slab: miss if origin is outside the slab.
            if o[axis] < lo[axis] || o[axis] > hi[axis] {
                return None;
            }
        } else {
            let inv = 1.0 / d[axis];
            let mut t0 = (lo[axis] - o[axis]) * inv;
            let mut t1 = (hi[axis] - o[axis]) * inv;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            t_min = t_min.max(t0);
            t_max = t_max.min(t1);
            if t_min > t_max {
                return None;
            }
        }
    }
    if t_min > EPS {
        Some(t_min)
    } else if t_max > EPS {
        Some(t_max)
    } else {
        None
    }
}
