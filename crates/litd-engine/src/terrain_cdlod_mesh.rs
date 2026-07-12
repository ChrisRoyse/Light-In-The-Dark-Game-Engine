//! Uniform-grid tile meshing and the per-vertex geomorph that makes CDLOD crack-free.
//!
//! Morph (Strugar 2010, sec. "Vertex Morph"): each vertex's grid index is nudged
//! toward the coarser (half-resolution) grid as the camera distance crosses the LOD
//! morph range. An odd-indexed vertex slides onto its lower even neighbour; at full
//! morph (`k = 1`) the grid contains four times fewer distinct vertices and *exactly*
//! matches the coarser LOD grid. Because morph is a continuous function of distance
//! -- identical across the whole mesh -- a finer tile is fully morphed precisely
//! where it meets a coarser neighbour, so their shared edge vertices coincide: no
//! cracks, no T-junctions. See [`super`].

use crate::math::Vec3;

use super::{HeightField, SelectedTile, TerrainConfig};

/// The `(start, end)` world-space distances over which a LOD morphs into its coarser
/// neighbour. `k = clamp((dist - start) / (end - start), 0, 1)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MorphRange {
    /// Distance at which morphing begins (`k` leaves 0).
    pub start: f32,
    /// Distance at which morphing completes (`k` reaches 1) -- the LOD boundary.
    pub end: f32,
}

impl MorphRange {
    /// Morph factor at `dist`, clamped to [0, 1].
    pub fn factor(&self, dist: f32) -> f32 {
        if self.end <= self.start {
            return 0.0;
        }
        ((dist - self.start) / (self.end - self.start)).clamp(0.0, 1.0)
    }
}

/// A meshed terrain vertex: final morphed world position, the morph factor used, and
/// the original integer grid coordinate (for debugging / GPU reconstruction).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerrainVertex {
    /// Final world-space position after morphing and height sampling.
    pub world: Vec3,
    /// Morph factor `k` applied to this vertex (0 = fine, 1 = fully coarse).
    pub morph_k: f32,
    /// Original (pre-morph) integer grid coordinate within the tile.
    pub grid: [u32; 2],
}

/// Mesh a selected tile into its `(grid_size + 1)^2` vertices, applying the CDLOD
/// per-vertex morph relative to `camera_xz`. Heights come from `field` (the single
/// source of truth). Vertices are row-major (`y` outer, `x` inner).
pub fn tile_vertices(
    config: &TerrainConfig,
    field: &HeightField,
    tile: &SelectedTile,
    camera_xz: crate::math::Vec2,
) -> Vec<TerrainVertex> {
    let n = config.grid_size;
    let morph = config.morph_range(tile.lod);
    let mut out = Vec::with_capacity(((n + 1) * (n + 1)) as usize);
    for j in 0..=n {
        for i in 0..=n {
            out.push(morphed_vertex(config, field, tile, camera_xz, &morph, i, j));
        }
    }
    out
}

fn morphed_vertex(
    config: &TerrainConfig,
    field: &HeightField,
    tile: &SelectedTile,
    camera_xz: crate::math::Vec2,
    morph: &MorphRange,
    i: u32,
    j: u32,
) -> TerrainVertex {
    let n = config.grid_size as f32;
    // Pre-morph world XZ for the distance metric (use the un-morphed sample point so
    // the morph factor itself is stable and matches the WGSL contract).
    let base_x = tile.origin.x + (i as f32 / n) * tile.size;
    let base_z = tile.origin.y + (j as f32 / n) * tile.size;
    let dx = base_x - camera_xz.x;
    let dz = base_z - camera_xz.y;
    let dist = (dx * dx + dz * dz).sqrt();
    let k = morph.factor(dist);

    // Slide odd indices toward the previous even index by k (degenerate-triangle
    // morph). `frac` is 1 for odd, 0 for even.
    let mi = i as f32 - (i & 1) as f32 * k;
    let mj = j as f32 - (j & 1) as f32 * k;
    let wx = tile.origin.x + (mi / n) * tile.size;
    let wz = tile.origin.y + (mj / n) * tile.size;
    let h = field.sample(wx, wz);
    TerrainVertex {
        world: Vec3::new(wx, h, wz),
        morph_k: k,
        grid: [i, j],
    }
}

/// The distinct edge vertices a tile contributes along one edge when **fully morphed**
/// (`k = 1`), deduplicated. At full morph, odd grid indices collapse onto even ones,
/// so a tile at LOD `l` (grid `N`) yields `N/2 + 1` distinct vertices per edge --
/// exactly the coarser LOD `l+1` grid over the same world span. Asserting a finer
/// tile's fully-morphed edge equals its coarser neighbour's edge is the crack-free
/// proof. `edge` selects which side: 0=-X, 1=+X, 2=-Z, 3=+Z.
pub fn edge_vertices_fully_morphed(
    config: &TerrainConfig,
    field: &HeightField,
    tile: &SelectedTile,
    edge: u8,
) -> Vec<Vec3> {
    let n = config.grid_size;
    let mut out = Vec::new();
    let mut last_key: Option<(i64, i64)> = None;
    for step in 0..=n {
        let (i, j) = match edge {
            0 => (0, step), // -X edge, varying j
            1 => (n, step), // +X edge
            2 => (step, 0), // -Z edge, varying i
            _ => (step, n), // +Z edge
        };
        // Full morph: collapse odd -> previous even.
        let mi = (i - (i & 1)) as f32;
        let mj = (j - (j & 1)) as f32;
        let wx = tile.origin.x + (mi / n as f32) * tile.size;
        let wz = tile.origin.y + (mj / n as f32) * tile.size;
        // Deduplicate collapsed neighbours by quantised world XZ.
        let key = (quantize(wx), quantize(wz));
        if last_key == Some(key) {
            continue;
        }
        last_key = Some(key);
        let h = field.sample(wx, wz);
        out.push(Vec3::new(wx, h, wz));
    }
    out
}

/// A tile's edge vertices at its NATIVE resolution (un-morphed, `k = 0`): all
/// `grid_size + 1` vertices along the edge. At a LOD seam the coarser tile is at the
/// inner edge of its range (morph `k = 0`), so its seam edge is native; the crack-free
/// proof asserts a finer neighbour's fully-morphed edge equals this native edge.
pub fn edge_vertices_native(
    config: &TerrainConfig,
    field: &HeightField,
    tile: &SelectedTile,
    edge: u8,
) -> Vec<Vec3> {
    let n = config.grid_size;
    let mut out = Vec::with_capacity((n + 1) as usize);
    for step in 0..=n {
        let (i, j) = match edge {
            0 => (0, step),
            1 => (n, step),
            2 => (step, 0),
            _ => (step, n),
        };
        let wx = tile.origin.x + (i as f32 / n as f32) * tile.size;
        let wz = tile.origin.y + (j as f32 / n as f32) * tile.size;
        out.push(Vec3::new(wx, field.sample(wx, wz), wz));
    }
    out
}

fn quantize(v: f32) -> i64 {
    (v as f64 * 1024.0).round() as i64
}
