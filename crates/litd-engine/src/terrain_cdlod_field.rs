//! Heightfield source-of-truth and the vertical-error (adaptive density) metric for
//! the CDLOD terrain runtime. See [`super`] for the algorithm overview.

use crate::math::Vec2;

use super::{TerrainConfig, TerrainError};

/// A square, row-major heightfield: `resolution * resolution` samples spanning
/// `world_size` world units from `origin` (its minimum corner). This is the single
/// source of truth every tile samples; nothing else stores terrain height.
#[derive(Debug, Clone, PartialEq)]
pub struct HeightField {
    resolution: u32,
    world_size: f32,
    origin: Vec2,
    heights: Vec<f32>,
}

impl HeightField {
    /// Build from explicit samples. Fails loud on a bad shape or non-finite value.
    pub fn new(
        resolution: u32,
        world_size: f32,
        origin: Vec2,
        heights: Vec<f32>,
    ) -> Result<Self, TerrainError> {
        let invalid = |field: &str, reason: String| TerrainError::InvalidConfig {
            field: field.to_string(),
            reason,
        };
        if resolution < 2 {
            return Err(invalid(
                "resolution",
                format!("must be >= 2, got {resolution}"),
            ));
        }
        if !(world_size.is_finite() && world_size > 0.0) {
            return Err(invalid(
                "world_size",
                format!("must be finite and > 0, got {world_size}"),
            ));
        }
        let expected = (resolution as usize) * (resolution as usize);
        if heights.len() != expected {
            return Err(invalid(
                "heights",
                format!(
                    "expected {expected} samples for resolution {resolution}, got {}",
                    heights.len()
                ),
            ));
        }
        if let Some(bad) = heights.iter().position(|h| !h.is_finite()) {
            return Err(invalid("heights", format!("sample {bad} is not finite")));
        }
        Ok(Self {
            resolution,
            world_size,
            origin,
            heights,
        })
    }

    /// A perfectly flat field at `height`. Useful for the flat-ground savings case.
    pub fn flat(
        resolution: u32,
        world_size: f32,
        origin: Vec2,
        height: f32,
    ) -> Result<Self, TerrainError> {
        let count = (resolution as usize) * (resolution as usize);
        Self::new(resolution, world_size, origin, vec![height; count])
    }

    /// Deterministic seeded terrain: two octaves of hash value-noise. No RNG crate,
    /// no wall-clock -- identical bytes for identical `(resolution, seed, amplitude)`
    /// on every machine (determinism valve #725).
    pub fn seeded(
        resolution: u32,
        world_size: f32,
        origin: Vec2,
        seed: u64,
        amplitude: f32,
    ) -> Result<Self, TerrainError> {
        let n = resolution as usize;
        let mut heights = vec![0.0f32; n * n];
        for y in 0..n {
            for x in 0..n {
                let fx = x as f32 / (resolution - 1) as f32;
                let fy = y as f32 / (resolution - 1) as f32;
                let low = value_noise(fx * 4.0, fy * 4.0, seed);
                let high = value_noise(fx * 13.0, fy * 13.0, seed ^ 0x9E37_79B9);
                heights[y * n + x] = amplitude * (0.7 * low + 0.3 * high);
            }
        }
        Self::new(resolution, world_size, origin, heights)
    }

    /// Samples per side.
    pub fn resolution(&self) -> u32 {
        self.resolution
    }

    /// World units per side.
    pub fn world_size(&self) -> f32 {
        self.world_size
    }

    /// Bilinearly sample height at a world XZ position, clamping to the field extent.
    pub fn sample(&self, world_x: f32, world_z: f32) -> f32 {
        let span = (self.resolution - 1) as f32;
        let u = ((world_x - self.origin.x) / self.world_size).clamp(0.0, 1.0) * span;
        let v = ((world_z - self.origin.y) / self.world_size).clamp(0.0, 1.0) * span;
        let x0 = u.floor() as u32;
        let y0 = v.floor() as u32;
        let x1 = (x0 + 1).min(self.resolution - 1);
        let y1 = (y0 + 1).min(self.resolution - 1);
        let tx = u - x0 as f32;
        let ty = v - y0 as f32;
        let h00 = self.at(x0, y0);
        let h10 = self.at(x1, y0);
        let h01 = self.at(x0, y1);
        let h11 = self.at(x1, y1);
        let top = h00 + (h10 - h00) * tx;
        let bot = h01 + (h11 - h01) * tx;
        top + (bot - top) * ty
    }

    fn at(&self, x: u32, y: u32) -> f32 {
        self.heights[(y * self.resolution + x) as usize]
    }

    /// Minimum sampled height.
    pub fn min_height(&self) -> f32 {
        self.heights.iter().copied().fold(f32::INFINITY, f32::min)
    }

    /// Maximum sampled height.
    pub fn max_height(&self) -> f32 {
        self.heights
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max)
    }
}

/// Hash-based value noise in [-1, 1], bilinearly interpolated between integer lattice
/// hashes. Deterministic and allocation-free.
fn value_noise(x: f32, y: f32, seed: u64) -> f32 {
    let xi = x.floor() as i64;
    let yi = y.floor() as i64;
    let tx = smooth(x - xi as f32);
    let ty = smooth(y - yi as f32);
    let c00 = lattice(xi, yi, seed);
    let c10 = lattice(xi + 1, yi, seed);
    let c01 = lattice(xi, yi + 1, seed);
    let c11 = lattice(xi + 1, yi + 1, seed);
    let top = c00 + (c10 - c00) * tx;
    let bot = c01 + (c11 - c01) * tx;
    top + (bot - top) * ty
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn lattice(x: i64, y: i64, seed: u64) -> f32 {
    let mut h = seed
        ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    // Map to [-1, 1].
    (h as f64 / u64::MAX as f64) as f32 * 2.0 - 1.0
}

/// Per-node vertical-error map: the Witcher-3-style adaptive-density metric. For each
/// candidate LOD level it records, per node, the maximum deviation of the true
/// heightfield from its bilinear coarse (half-resolution) approximation. Where that
/// error is below a threshold (flat ground) the quadtree may stop subdividing early,
/// saving raster work without introducing visible error.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionErrorMap {
    threshold: f32,
    /// `errors[lod]` is a `nodes_per_side(lod)^2` row-major grid of max vertical
    /// error for nodes at that LOD.
    errors: Vec<Vec<f32>>,
}

impl RegionErrorMap {
    /// Build the map for a config over a field, sampling each node's interior for the
    /// coarse-vs-fine deviation. `threshold` is the world-unit error below which a
    /// node is considered flat enough to coarsen.
    pub fn build(
        config: &TerrainConfig,
        field: &HeightField,
        threshold: f32,
    ) -> Result<Self, TerrainError> {
        if !(threshold.is_finite() && threshold >= 0.0) {
            return Err(TerrainError::InvalidConfig {
                field: "threshold".to_string(),
                reason: format!("must be finite and >= 0, got {threshold}"),
            });
        }
        let mut errors = Vec::with_capacity(config.lod_count as usize);
        for lod in 0..config.lod_count {
            let per_side = config.leaf_nodes_per_side() >> lod;
            let per_side = per_side.max(1);
            let size = config.node_size(lod);
            let mut grid = vec![0.0f32; (per_side as usize) * (per_side as usize)];
            for ny in 0..per_side {
                for nx in 0..per_side {
                    let ox = config.origin.x + nx as f32 * size;
                    let oy = config.origin.y + ny as f32 * size;
                    grid[(ny * per_side + nx) as usize] = node_max_error(field, ox, oy, size);
                }
            }
            errors.push(grid);
        }
        Ok(Self { threshold, errors })
    }

    /// True if the node at `(lod, nx, ny)` is flat enough (max error < threshold) to
    /// stop subdividing here. LOD 0 can never coarsen further.
    pub fn can_coarsen(&self, lod: u32, nx: u32, ny: u32) -> bool {
        if lod == 0 || lod as usize >= self.errors.len() {
            return false;
        }
        let grid = &self.errors[lod as usize];
        let per_side = (grid.len() as f64).sqrt() as u32;
        if nx >= per_side || ny >= per_side {
            return false;
        }
        grid[(ny * per_side + nx) as usize] < self.threshold
    }

    /// Maximum vertical error recorded at `lod` (diagnostic / FSV readback).
    pub fn max_error_at(&self, lod: u32) -> f32 {
        self.errors
            .get(lod as usize)
            .map(|g| g.iter().copied().fold(0.0, f32::max))
            .unwrap_or(0.0)
    }
}

/// Max deviation over a 5x5 interior probe of a node between the true height and the
/// bilinear interpolation of the node's four corner heights (its coarse approximation).
fn node_max_error(field: &HeightField, ox: f32, oy: f32, size: f32) -> f32 {
    let h00 = field.sample(ox, oy);
    let h10 = field.sample(ox + size, oy);
    let h01 = field.sample(ox, oy + size);
    let h11 = field.sample(ox + size, oy + size);
    let mut max = 0.0f32;
    for j in 0..=4 {
        for i in 0..=4 {
            let tx = i as f32 / 4.0;
            let ty = j as f32 / 4.0;
            let top = h00 + (h10 - h00) * tx;
            let bot = h01 + (h11 - h01) * tx;
            let coarse = top + (bot - top) * ty;
            let truth = field.sample(ox + tx * size, oy + ty * size);
            max = max.max((truth - coarse).abs());
        }
    }
    max
}
