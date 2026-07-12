// CDLOD terrain morph vertex shader (first-party, wgpu 27 / WGSL).
//
// Doctrine #1746: classic uniform vertex-grid + indirect instanced draw. NO mesh
// shaders, NO task shaders, NO meshlet / virtual-geometry constructs appear here.
//
// The morph matches litd_engine::terrain_cdlod::mesh exactly: an odd grid index is
// slid toward its previous even neighbour by the morph factor k, and height is
// resampled at the morphed XZ. At k = 1 the grid collapses onto the coarser LOD grid,
// so a finer tile fully morphed at a LOD boundary shares exact edge vertices with its
// coarser neighbour (no cracks / T-junctions).

struct TerrainTileInstance {
    origin_xz: vec2<f32>,
    size: f32,
    lod: u32,
    morph_start: f32,
    morph_end: f32,
    pad0: f32,
    pad1: f32,
};

struct Camera {
    view_proj: mat4x4<f32>,
    camera_xz: vec2<f32>,
    grid_size: f32,
    height_scale: f32,
};

@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var<storage, read> instances: array<TerrainTileInstance>;
@group(2) @binding(0) var height_map: texture_2d<f32>;
@group(2) @binding(1) var height_sampler: sampler;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) morph_k: f32,
};

// Morph factor: 0 outside the morph zone, ramping to 1 at the LOD boundary.
fn litd_cdlod_morph_factor(dist: f32, morph_start: f32, morph_end: f32) -> f32 {
    if (morph_end <= morph_start) {
        return 0.0;
    }
    return clamp((dist - morph_start) / (morph_end - morph_start), 0.0, 1.0);
}

// Slide odd grid indices toward the previous even index by k. `grid` is the integer
// (i, j) coordinate in [0, grid_size]. Returns morphed grid coordinates.
fn litd_cdlod_morph_grid(grid: vec2<f32>, k: f32) -> vec2<f32> {
    let odd = vec2<f32>(f32(u32(grid.x) & 1u), f32(u32(grid.y) & 1u));
    return grid - odd * k;
}

fn litd_cdlod_sample_height(world_xz: vec2<f32>, origin_xz: vec2<f32>, size: f32) -> f32 {
    let uv = (world_xz - origin_xz) / size;
    return textureSampleLevel(height_map, height_sampler, uv, 0.0).r * camera.height_scale;
}

@vertex
fn litd_cdlod_vs(
    @location(0) grid_ij: vec2<f32>,
    @builtin(instance_index) instance_index: u32,
) -> VsOut {
    let inst = instances[instance_index];
    let n = camera.grid_size;

    // Pre-morph world XZ drives the (stable) distance metric.
    let base_xz = inst.origin_xz + (grid_ij / n) * inst.size;
    let dist = length(base_xz - camera.camera_xz);
    let k = litd_cdlod_morph_factor(dist, inst.morph_start, inst.morph_end);

    let morphed = litd_cdlod_morph_grid(grid_ij, k);
    let world_xz = inst.origin_xz + (morphed / n) * inst.size;
    let height = litd_cdlod_sample_height(world_xz, inst.origin_xz, inst.size);
    let world_pos = vec3<f32>(world_xz.x, height, world_xz.y);

    var out: VsOut;
    out.clip_pos = camera.view_proj * vec4<f32>(world_pos, 1.0);
    out.world_pos = world_pos;
    out.morph_k = k;
    return out;
}

@fragment
fn litd_cdlod_fs(in: VsOut) -> @location(0) vec4<f32> {
    // Placeholder shade: the render children bind per-tile splat weights here.
    let shade = 0.5 + 0.5 * in.morph_k;
    return vec4<f32>(shade, shade, shade, 1.0);
}
