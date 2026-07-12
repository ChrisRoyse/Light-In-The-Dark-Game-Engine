//! Quadtree LOD selection: the distance-driven per-frame subdivision that CDLOD does
//! in a compute pass. Kept CPU-side and deterministic here (determinism valve #725);
//! the render children (#806-#817) drive the same decision on the GPU using the
//! [`super::gpu`] arg structs. See [`super`] for the algorithm.

use crate::math::Vec2;

use super::{RegionErrorMap, TerrainConfig, TerrainError};

/// One selected quadtree node to draw: a uniform grid tile of `size` world units at
/// `origin`, morphed toward the LOD `lod + 1` grid. Because selection is a pure
/// function of distance, the same node coordinates are produced every frame the
/// camera is in the same cell -- which is what lets the streaming atlas key on them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelectedTile {
    /// LOD level of this tile (0 = finest).
    pub lod: u32,
    /// Node grid X index at this LOD level.
    pub node_x: u32,
    /// Node grid Y index at this LOD level.
    pub node_y: u32,
    /// World XZ of the tile's minimum corner.
    pub origin: Vec2,
    /// World size of the tile per side.
    pub size: f32,
}

/// The full set of tiles selected for one camera position, plus per-LOD counts for
/// vertex-budget readback.
#[derive(Debug, Clone, PartialEq)]
pub struct LodSelection {
    /// Selected tiles, in deterministic depth-first quadtree order.
    pub tiles: Vec<SelectedTile>,
    /// `per_lod_counts[l]` = number of selected tiles at LOD `l`.
    pub per_lod_counts: Vec<u32>,
}

impl LodSelection {
    /// Total drawn vertex budget: `tiles * (grid_size + 1)^2`. Constant vertex grids
    /// mean this depends only on the number of selected tiles, never on world size.
    pub fn vertex_budget(&self, grid_size: u32) -> u64 {
        let n = grid_size as u64 + 1;
        self.tiles.len() as u64 * n * n
    }

    /// Number of distinct LOD levels actually present (the number of visible "rings").
    pub fn active_lod_count(&self) -> u32 {
        self.per_lod_counts.iter().filter(|&&c| c > 0).count() as u32
    }
}

/// Select the CDLOD tile set for `camera_xz`. When `region_error` is supplied, flat
/// nodes coarsen early (adaptive density). Fails loud on a bad config.
pub fn select_tiles(
    config: &TerrainConfig,
    camera_xz: Vec2,
    region_error: Option<&RegionErrorMap>,
) -> Result<LodSelection, TerrainError> {
    config.validate()?;
    if !(camera_xz.x.is_finite() && camera_xz.y.is_finite()) {
        return Err(TerrainError::InvalidConfig {
            field: "camera_xz".to_string(),
            reason: "camera position must be finite".to_string(),
        });
    }
    let mut tiles = Vec::new();
    // Single root node at the coarsest LOD covers the whole terrain.
    select_node(
        config,
        camera_xz,
        region_error,
        config.lod_count - 1,
        0,
        0,
        &mut tiles,
    );
    let mut per_lod_counts = vec![0u32; config.lod_count as usize];
    for t in &tiles {
        per_lod_counts[t.lod as usize] += 1;
    }
    Ok(LodSelection {
        tiles,
        per_lod_counts,
    })
}

fn select_node(
    config: &TerrainConfig,
    camera_xz: Vec2,
    region_error: Option<&RegionErrorMap>,
    lod: u32,
    nx: u32,
    ny: u32,
    out: &mut Vec<SelectedTile>,
) {
    let size = config.node_size(lod);
    let origin = Vec2::new(
        config.origin.x + nx as f32 * size,
        config.origin.y + ny as f32 * size,
    );
    let tile = SelectedTile {
        lod,
        node_x: nx,
        node_y: ny,
        origin,
        size,
    };

    // Leaf level: nothing finer to subdivide into.
    if lod == 0 {
        out.push(tile);
        return;
    }
    // Adaptive density: flat enough to stop here.
    if let Some(err) = region_error {
        if err.can_coarsen(lod, nx, ny) {
            out.push(tile);
            return;
        }
    }
    // Subdivide iff the finer LOD's visibility range reaches this node.
    let dist = nearest_dist(camera_xz, origin, size);
    if dist > config.lod_range(lod - 1) {
        // Finer LOD does not reach -> draw the whole node at this level.
        out.push(tile);
        return;
    }
    // Recurse into the four children at the finer level.
    let child_lod = lod - 1;
    for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        select_node(
            config,
            camera_xz,
            region_error,
            child_lod,
            nx * 2 + dx,
            ny * 2 + dy,
            out,
        );
    }
}

/// Distance from a point to the nearest point of an axis-aligned square [origin,
/// origin+size] in the XZ plane. Zero when inside the square.
fn nearest_dist(point: Vec2, origin: Vec2, size: f32) -> f32 {
    let dx = (origin.x - point.x)
        .max(0.0)
        .max(point.x - (origin.x + size));
    let dy = (origin.y - point.y)
        .max(0.0)
        .max(point.y - (origin.y + size));
    (dx * dx + dy * dy).sqrt()
}

/// Maximum LOD-level gap between any two spatially adjacent selected tiles. A CDLOD
/// selection with power-of-two range multiplier stays 2:1 balanced, so this must be
/// `<= 1` -- a necessary condition for the per-vertex morph to close every seam.
/// O(n^2) over tiles; intended for FSV over the minimal-sufficient tile set.
pub fn max_neighbor_lod_gap(selection: &LodSelection) -> u32 {
    let tiles = &selection.tiles;
    let mut gap = 0u32;
    for (i, a) in tiles.iter().enumerate() {
        for b in &tiles[i + 1..] {
            if tiles_adjacent(a, b) {
                gap = gap.max(a.lod.abs_diff(b.lod));
            }
        }
    }
    gap
}

/// True if two tiles share a boundary edge (touch along a segment, not just a corner).
fn tiles_adjacent(a: &SelectedTile, b: &SelectedTile) -> bool {
    let (a_min_x, a_max_x) = (a.origin.x, a.origin.x + a.size);
    let (a_min_y, a_max_y) = (a.origin.y, a.origin.y + a.size);
    let (b_min_x, b_max_x) = (b.origin.x, b.origin.x + b.size);
    let (b_min_y, b_max_y) = (b.origin.y, b.origin.y + b.size);
    let eps = 1e-3 * a.size.min(b.size);
    let touch_x = (a_max_x - b_min_x).abs() < eps || (b_max_x - a_min_x).abs() < eps;
    let touch_y = (a_max_y - b_min_y).abs() < eps || (b_max_y - a_min_y).abs() < eps;
    // Overlap on the perpendicular axis (shared segment, not just a point).
    let overlap_y = a_min_y < b_max_y - eps && b_min_y < a_max_y - eps;
    let overlap_x = a_min_x < b_max_x - eps && b_min_x < a_max_x - eps;
    (touch_x && overlap_y) || (touch_y && overlap_x)
}
