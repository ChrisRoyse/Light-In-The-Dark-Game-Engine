//! GPU contract for the CDLOD terrain: the first-party WGSL morph vertex shader plus
//! the indirect-draw argument and per-tile instance structs the render children
//! (#806-#817) bind. Doctrine #1746: this is a classic uniform vertex-grid +
//! `draw_indexed_indirect` instanced path. There are NO mesh-shader entry points and
//! NO virtual-geometry / cluster-culling constructs; [`validate_shader_contract`]
//! asserts that at build time.

use bytemuck::{Pod, Zeroable};

use super::TerrainError;

/// First-party WGSL implementing the CDLOD per-vertex morph (matches the CPU morph in
/// [`super::mesh`]). Included as a shader source string for the render pipeline.
pub const TERRAIN_CDLOD_WGSL: &str = include_str!("terrain_cdlod.wgsl");

/// Standard indexed indirect-draw arguments (matches `wgpu`/Vulkan
/// `VkDrawIndexedIndirectCommand` layout) for one instanced terrain draw covering all
/// selected tiles with a single shared grid index buffer.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Pod, Zeroable)]
pub struct TerrainDrawArgs {
    /// Indices per tile grid (`grid_size * grid_size * 6`).
    pub index_count: u32,
    /// Number of selected tiles drawn as instances.
    pub instance_count: u32,
    /// First index into the shared grid index buffer.
    pub first_index: u32,
    /// Base vertex added to each index.
    pub base_vertex: i32,
    /// First instance (tile) index.
    pub first_instance: u32,
}

impl TerrainDrawArgs {
    /// Build args for `instance_count` tiles of `grid_size` quads per side.
    pub fn for_tiles(grid_size: u32, instance_count: u32) -> Self {
        Self {
            index_count: grid_size * grid_size * 6,
            instance_count,
            first_index: 0,
            base_vertex: 0,
            first_instance: 0,
        }
    }
}

/// Per-tile instance data the vertex shader reads to place and morph a shared unit
/// grid. 32 bytes, 16-byte aligned fields, tightly `Pod` for a storage/instance buffer.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct TerrainTileInstance {
    /// World XZ of the tile minimum corner.
    pub origin_xz: [f32; 2],
    /// World size of the tile per side.
    pub size: f32,
    /// LOD level (for debug / material selection).
    pub lod: u32,
    /// Morph range start distance.
    pub morph_start: f32,
    /// Morph range end distance.
    pub morph_end: f32,
    /// Padding to 32 bytes / 16-byte stride multiple.
    pub _pad: [f32; 2],
}

impl TerrainTileInstance {
    /// Build instance data from a selected tile and its morph range.
    pub fn new(origin_xz: [f32; 2], size: f32, lod: u32, morph_start: f32, morph_end: f32) -> Self {
        Self {
            origin_xz,
            size,
            lod,
            morph_start,
            morph_end,
            _pad: [0.0; 2],
        }
    }
}

/// True if the terrain WGSL declares any mesh-shader / task-shader / virtual-geometry
/// entry point. Must be `false` per doctrine #1746. Line comments are stripped first so
/// that documentation *mentioning* the forbidden constructs does not trip the check.
pub fn terrain_shader_uses_mesh_shaders() -> bool {
    let code = strip_line_comments(TERRAIN_CDLOD_WGSL);
    code.contains("@mesh") || code.contains("@task") || code.contains("meshlet")
}

/// Remove `//` line comments so contract scans see only executable WGSL.
fn strip_line_comments(src: &str) -> String {
    src.lines()
        .map(|line| match line.find("//") {
            Some(idx) => &line[..idx],
            None => line,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Validate the shader contract: a vertex entry point exists, the morph helper is
/// present, and no mesh-shader constructs are used. Fails loud so a shader edit that
/// breaks the contract is caught at FSV time, not on the GPU.
pub fn validate_shader_contract() -> Result<(), TerrainError> {
    let src = TERRAIN_CDLOD_WGSL;
    let require = |needle: &str, what: &str| -> Result<(), TerrainError> {
        if src.contains(needle) {
            Ok(())
        } else {
            Err(TerrainError::InvalidConfig {
                field: "terrain_cdlod.wgsl".to_string(),
                reason: format!("missing {what} (expected to find `{needle}`)"),
            })
        }
    };
    require("@vertex", "vertex entry point")?;
    require("fn litd_cdlod_morph", "CDLOD morph helper")?;
    require("TerrainTileInstance", "per-tile instance struct")?;
    if terrain_shader_uses_mesh_shaders() {
        return Err(TerrainError::InvalidConfig {
            field: "terrain_cdlod.wgsl".to_string(),
            reason: "uses mesh/task shaders or meshlets, forbidden by doctrine #1746".to_string(),
        });
    }
    Ok(())
}
