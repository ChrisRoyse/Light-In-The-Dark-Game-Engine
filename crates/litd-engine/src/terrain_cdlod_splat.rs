//! Per-tile material splat hooks. Virtual texturing is deliberately deferred (issue
//! WATCH item); stylized art fits per-tile splat maps, so the runtime exposes a
//! height/slope-driven splat sampler that produces normalized per-layer weights. The
//! render children bind these as a per-tile splat weight texture; here they are pure,
//! deterministic functions of the source heightfield so they can be FSV'd headlessly.

use super::{HeightField, TerrainError};

/// One splat layer's placement rule: it is favoured within a height band and up to a
/// maximum slope. Weights are soft (linear falloff) so blends are smooth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplatLayer {
    /// Preferred world height (band centre).
    pub height_center: f32,
    /// Half-width of the height band; beyond `center +/- width` the height weight is 0.
    pub height_width: f32,
    /// Maximum slope (rise/run) this layer tolerates before its weight decays to 0.
    pub max_slope: f32,
}

impl SplatLayer {
    /// Construct with validation.
    pub fn new(
        height_center: f32,
        height_width: f32,
        max_slope: f32,
    ) -> Result<Self, TerrainError> {
        if !(height_width.is_finite() && height_width > 0.0) {
            return Err(TerrainError::InvalidConfig {
                field: "height_width".to_string(),
                reason: format!("must be finite and > 0, got {height_width}"),
            });
        }
        if !(max_slope.is_finite() && max_slope >= 0.0) {
            return Err(TerrainError::InvalidConfig {
                field: "max_slope".to_string(),
                reason: format!("must be finite and >= 0, got {max_slope}"),
            });
        }
        Ok(Self {
            height_center,
            height_width,
            max_slope,
        })
    }

    fn raw_weight(&self, height: f32, slope: f32) -> f32 {
        let hz = (1.0 - (height - self.height_center).abs() / self.height_width).max(0.0);
        let sz = if self.max_slope <= 0.0 {
            if slope <= 0.0 { 1.0 } else { 0.0 }
        } else {
            (1.0 - slope / self.max_slope).max(0.0)
        };
        hz * sz
    }
}

/// A resolved splat sample: per-layer weights that sum to 1 (or an explicit all-zero
/// with `dominant = None` when no layer applies -- callers treat that as the base
/// layer).
#[derive(Debug, Clone, PartialEq)]
pub struct SplatSample {
    /// Normalized weight per layer, same order as the set's layers.
    pub weights: Vec<f32>,
    /// Index of the highest-weight layer, if any layer has non-zero weight.
    pub dominant: Option<usize>,
}

impl SplatSample {
    /// Sum of weights (1.0 when any layer applies, 0.0 otherwise). FSV readback.
    pub fn weight_sum(&self) -> f32 {
        self.weights.iter().sum()
    }
}

/// An ordered set of splat layers sampled against a heightfield.
#[derive(Debug, Clone, PartialEq)]
pub struct TerrainSplatSet {
    layers: Vec<SplatLayer>,
}

impl TerrainSplatSet {
    /// Build from at least one layer.
    pub fn new(layers: Vec<SplatLayer>) -> Result<Self, TerrainError> {
        if layers.is_empty() {
            return Err(TerrainError::InvalidConfig {
                field: "layers".to_string(),
                reason: "a splat set needs at least one layer".to_string(),
            });
        }
        Ok(Self { layers })
    }

    /// Number of layers.
    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    /// Sample normalized splat weights at a world XZ position. Slope is estimated by
    /// central differences of the heightfield at `epsilon` spacing.
    pub fn sample(
        &self,
        field: &HeightField,
        world_x: f32,
        world_z: f32,
        epsilon: f32,
    ) -> SplatSample {
        let eps = epsilon.max(1e-4);
        let h = field.sample(world_x, world_z);
        let hx = field.sample(world_x + eps, world_z) - field.sample(world_x - eps, world_z);
        let hz = field.sample(world_x, world_z + eps) - field.sample(world_x, world_z - eps);
        let slope = ((hx * hx + hz * hz).sqrt()) / (2.0 * eps);

        let raw: Vec<f32> = self.layers.iter().map(|l| l.raw_weight(h, slope)).collect();
        let sum: f32 = raw.iter().sum();
        if sum <= 0.0 {
            return SplatSample {
                weights: vec![0.0; raw.len()],
                dominant: None,
            };
        }
        let weights: Vec<f32> = raw.iter().map(|w| w / sum).collect();
        let dominant = weights
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i);
        SplatSample { weights, dominant }
    }
}
