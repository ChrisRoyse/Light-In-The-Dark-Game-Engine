// Hi-Z depth-pyramid max-reduction downsample (issue #1740).
//
// Reduces mip `src` to the next-coarser mip `dst`, storing the MAXIMUM of each 2x2
// child block (the farthest nearest-surface depth over the region). The CPU model in
// `hiz_pyramid.rs` (HiZPyramid::build) mirrors this exactly and is the FSV source of
// truth; this shader is the GPU lowering. Odd source dimensions clamp the right/bottom
// samples so a wider parent never reads out of bounds.

struct HiZReduceParams {
    src_width: u32,
    src_height: u32,
    dst_width: u32,
    dst_height: u32,
};

@group(0) @binding(0) var<storage, read> src_depth: array<f32>;
@group(0) @binding(1) var<storage, read_write> dst_depth: array<f32>;
@group(0) @binding(2) var<uniform> params: HiZReduceParams;

fn litd_src_texel(x: u32, y: u32) -> f32 {
    let cx = min(x, params.src_width - 1u);
    let cy = min(y, params.src_height - 1u);
    return src_depth[cy * params.src_width + cx];
}

@compute @workgroup_size(8, 8, 1)
fn litd_hiz_reduce(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dx = gid.x;
    let dy = gid.y;
    if (dx >= params.dst_width || dy >= params.dst_height) {
        return;
    }
    let sx = dx * 2u;
    let sy = dy * 2u;
    var m = litd_src_texel(sx, sy);
    m = max(m, litd_src_texel(sx + 1u, sy));
    m = max(m, litd_src_texel(sx, sy + 1u));
    m = max(m, litd_src_texel(sx + 1u, sy + 1u));
    dst_depth[dy * params.dst_width + dx] = m;
}
