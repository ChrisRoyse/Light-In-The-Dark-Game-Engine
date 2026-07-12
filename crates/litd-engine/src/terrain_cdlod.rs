//! CDLOD (Continuous Distance-dependent Level Of Detail) GPU-driven terrain runtime.
//!
//! Research basis: Filip Strugar, "Continuous Distance-Dependent Level of Detail for
//! Rendering Heightmaps" (2010) -- `fstrugar/CDLOD`,
//! <https://aggrobird.com/files/cdlod_latest.pdf>. The runtime keeps the source
//! heightfield as the single content-addressed source of truth (like clipmap
//! approaches), structures LOD around a quadtree of uniform vertex grids (Ulrich
//! chunked LOD), and selects LOD as a direct function of 3D-ish distance so the LOD
//! function is identical across the whole mesh. Continuous transitions use per-vertex
//! geomorphing that snaps to the coarser grid over the last portion of each LOD range,
//! which is what makes adjacent LOD tiles share exact edge vertices (no cracks /
//! T-junctions).
//!
//! Doctrine #1746 (WATCH): classic uniform vertex-grid tiles drawn by indirect
//! instanced draws ONLY. NO Nanite-style virtual geometry, NO mesh shaders. See
//! [`gpu`] for the first-party WGSL morph contract and the indirect-draw arg structs.
//!
//! Determinism valve #725: every selection / mesh / streaming decision here is pure
//! integer / `f32` math seeded from content, with NO wall-clock and NO RNG crate, so
//! the runtime is reproducible and its tile keys are content-addressed (Calyx #1348 /
//! #1116 ingestible).

use crate::math::Vec2;

#[path = "terrain_cdlod_error.rs"]
mod error;
#[path = "terrain_cdlod_field.rs"]
mod field;
#[path = "terrain_cdlod_gpu.rs"]
mod gpu;
#[path = "terrain_cdlod_mesh.rs"]
mod mesh;
#[path = "terrain_cdlod_select.rs"]
mod select;
#[path = "terrain_cdlod_splat.rs"]
mod splat;
#[path = "terrain_cdlod_stream.rs"]
mod stream;

pub use error::TerrainError;
pub use field::{HeightField, RegionErrorMap};
pub use gpu::{
    TERRAIN_CDLOD_WGSL, TerrainDrawArgs, TerrainTileInstance, terrain_shader_uses_mesh_shaders,
    validate_shader_contract,
};
pub use mesh::{
    MorphRange, TerrainVertex, edge_vertices_fully_morphed, edge_vertices_native, tile_vertices,
};
pub use select::{LodSelection, SelectedTile, max_neighbor_lod_gap, select_tiles};
pub use splat::{SplatLayer, SplatSample, TerrainSplatSet};
pub use stream::{NodeAtlas, StreamUpdate, TileKey};

#[cfg(test)]
#[path = "terrain_cdlod_tests.rs"]
mod tests;

/// Immutable configuration of a CDLOD terrain instance.
///
/// The quadtree has `lod_count` levels. LOD `0` is the finest (leaf) level; the root
/// node is at LOD `lod_count - 1` and covers the whole terrain. A node at LOD `l`
/// covers a world square of side `leaf_node_size * 2^l`, so the terrain is
/// `leaf_node_size * 2^(lod_count - 1)` units per side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerrainConfig {
    /// Number of LOD levels (>= 1). The root node sits at LOD `lod_count - 1`.
    pub lod_count: u32,
    /// World size of a single LOD-0 (leaf) node, in world units (> 0).
    pub leaf_node_size: f32,
    /// Quads per side of every uniform tile grid. MUST be even and >= 2 so that a
    /// fully-morphed odd-indexed vertex collapses exactly onto the coarser grid.
    pub grid_size: u32,
    /// Visibility range of the finest LOD (LOD 0), in world units (> 0).
    pub lod0_range: f32,
    /// Multiplier applied to the LOD range per coarser level (> 1, typically 2.0).
    pub range_mult: f32,
    /// Fraction of a LOD range at which geomorphing begins (0..1, typically 0.66).
    /// Morph completes (reaches k=1) exactly at the LOD range boundary, guaranteeing
    /// the tile matches the coarser neighbour's grid where they meet.
    pub morph_start_ratio: f32,
    /// World XZ position of the terrain's minimum corner.
    pub origin: Vec2,
}

impl TerrainConfig {
    /// Construct and validate a config. Fails loud (no silent clamping) on any
    /// out-of-contract field so callers see exactly what is wrong.
    pub fn new(
        lod_count: u32,
        leaf_node_size: f32,
        grid_size: u32,
        lod0_range: f32,
        range_mult: f32,
        morph_start_ratio: f32,
        origin: Vec2,
    ) -> Result<Self, TerrainError> {
        let config = Self {
            lod_count,
            leaf_node_size,
            grid_size,
            lod0_range,
            range_mult,
            morph_start_ratio,
            origin,
        };
        config.validate()?;
        Ok(config)
    }

    /// Validate every invariant. Returns [`TerrainError::InvalidConfig`] naming
    /// the offending field and how to fix it.
    pub fn validate(&self) -> Result<(), TerrainError> {
        let invalid = |field: &str, reason: String| TerrainError::InvalidConfig {
            field: field.to_string(),
            reason,
        };
        if self.lod_count == 0 {
            return Err(invalid("lod_count", "must be >= 1".to_string()));
        }
        if self.lod_count > 24 {
            return Err(invalid(
                "lod_count",
                format!("{} exceeds the sane maximum of 24 levels", self.lod_count),
            ));
        }
        if !(self.leaf_node_size.is_finite() && self.leaf_node_size > 0.0) {
            return Err(invalid(
                "leaf_node_size",
                format!("must be finite and > 0, got {}", self.leaf_node_size),
            ));
        }
        if self.grid_size < 2 || self.grid_size % 2 != 0 {
            return Err(invalid(
                "grid_size",
                format!(
                    "must be even and >= 2 for crack-free morphing, got {}",
                    self.grid_size
                ),
            ));
        }
        if !(self.lod0_range.is_finite() && self.lod0_range > 0.0) {
            return Err(invalid(
                "lod0_range",
                format!("must be finite and > 0, got {}", self.lod0_range),
            ));
        }
        if !(self.range_mult.is_finite() && self.range_mult > 1.0) {
            return Err(invalid(
                "range_mult",
                format!(
                    "must be finite and > 1 so coarser LODs reach farther, got {}",
                    self.range_mult
                ),
            ));
        }
        if !(self.morph_start_ratio.is_finite()
            && self.morph_start_ratio >= 0.0
            && self.morph_start_ratio < 1.0)
        {
            return Err(invalid(
                "morph_start_ratio",
                format!("must be in [0, 1), got {}", self.morph_start_ratio),
            ));
        }
        if !(self.origin.x.is_finite() && self.origin.y.is_finite()) {
            return Err(invalid("origin", "must be finite".to_string()));
        }
        Ok(())
    }

    /// World size of one node at LOD `lod` (`leaf_node_size * 2^lod`).
    pub fn node_size(&self, lod: u32) -> f32 {
        self.leaf_node_size * (1u64 << lod) as f32
    }

    /// Visibility range of LOD `lod` (`lod0_range * range_mult^lod`).
    pub fn lod_range(&self, lod: u32) -> f32 {
        self.lod0_range * self.range_mult.powi(lod as i32)
    }

    /// Total world size per side (`leaf_node_size * 2^(lod_count - 1)`).
    pub fn world_size(&self) -> f32 {
        self.node_size(self.lod_count - 1)
    }

    /// Number of leaf (LOD-0) nodes per side (`2^(lod_count - 1)`).
    pub fn leaf_nodes_per_side(&self) -> u32 {
        1u32 << (self.lod_count - 1)
    }

    /// Vertices in a single tile grid (`(grid_size + 1)^2`).
    pub fn tile_vertex_count(&self) -> u64 {
        let n = self.grid_size as u64 + 1;
        n * n
    }

    /// Geomorph range for `lod`: `(start, end)` distances. Morph starts at
    /// `lerp(range(lod-1), range(lod), morph_start_ratio)` and completes at
    /// `range(lod)` -- the boundary with the coarser neighbour -- so a tile is fully
    /// morphed to the coarser grid exactly where it gives way to that neighbour.
    pub fn morph_range(&self, lod: u32) -> MorphRange {
        let end = self.lod_range(lod);
        let inner = if lod == 0 {
            0.0
        } else {
            self.lod_range(lod - 1)
        };
        let start = inner + (end - inner) * self.morph_start_ratio;
        MorphRange { start, end }
    }
}
