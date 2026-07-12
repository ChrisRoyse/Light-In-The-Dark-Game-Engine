// Two-phase GPU-driven occlusion cull compute pass (issue #1740).
//
// Phase 2 of the pipeline: every frustum-visible instance is re-tested against the
// Hi-Z pyramid built from phase-1 (previous-frame-visible) depth. Survivors that were
// NOT drawn in phase 1 append an indirect draw command and bump an atomic draw counter,
// which drives `multi_draw_indirect_count` (DX12 ExecuteIndirect). The CPU model in
// `two_phase_occlusion.rs` (plan_two_phase) is the FSV source of truth and mirrors this
// exactly; this shader is the GPU lowering.
//
// Deliberately NOT the Nanite path: no 64-bit visibility buffer, no compute SW raster,
// no mesh shaders -- blocked/fragile on min-spec DX12 iGPUs (#1740).
//
// wgpu 27 reality (verified for #1740, recorded in-issue): MULTI_DRAW_INDIRECT_COUNT is
// a native-only Features bit; the count buffer is a separate u32 the driver clamps the
// draw count against. On the Intel-advisory path the host forces the CPU-culled
// non-indirect route instead of dispatching this shader (explicit flag, not a fallback).

struct InstanceBounds {
    // xyz = aabb min, w = nearest device depth in [0,1]
    min_depth: vec4<f32>,
    // xyz = aabb max
    max_key: vec4<f32>,
    // screen rect: (min_x, min_y, max_x, max_y) normalized [0,1]
    rect: vec4<f32>,
};

struct FrustumPlane {
    normal_distance: vec4<f32>,
};

struct CullParams {
    instance_count: u32,
    plane_count: u32,
    hiz_base_width: u32,
    hiz_base_height: u32,
    hiz_level_count: u32,
    flags: u32,          // bit0 = hzb_enabled
    occlusion_bias: f32,
    index_count: u32,    // shared index count for the batched mesh
};

struct IndirectDrawCommand {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
};

struct DrawCount {
    value: atomic<u32>,
};

@group(0) @binding(0) var<storage, read> instance_bounds: array<InstanceBounds>;
@group(0) @binding(1) var<storage, read> frustum_planes: array<FrustumPlane>;
// Packed Hi-Z mip chain: level offsets in `hiz_level_offset`, dims in `hiz_level_dim`.
@group(0) @binding(2) var<storage, read> hiz_depth: array<f32>;
@group(0) @binding(3) var<storage, read> hiz_level_offset: array<u32>;
@group(0) @binding(4) var<storage, read> hiz_level_dim: array<vec2<u32>>;
// One entry per instance = index of last frame's visible set (1 = drawn in phase 1).
@group(0) @binding(5) var<storage, read> previously_visible: array<u32>;
@group(0) @binding(6) var<storage, read_write> draw_commands: array<IndirectDrawCommand>;
@group(0) @binding(7) var<storage, read_write> draw_count: DrawCount;
@group(0) @binding(8) var<uniform> params: CullParams;

fn litd_frustum_visible(i: u32) -> bool {
    let b = instance_bounds[i];
    for (var p = 0u; p < params.plane_count; p = p + 1u) {
        let plane = frustum_planes[p].normal_distance;
        var positive = b.min_depth.xyz;
        if (plane.x >= 0.0) { positive.x = b.max_key.x; }
        if (plane.y >= 0.0) { positive.y = b.max_key.y; }
        if (plane.z >= 0.0) { positive.z = b.max_key.z; }
        if (dot(plane.xyz, positive) + plane.w < 0.0) {
            return false;
        }
    }
    return true;
}

fn litd_axis_lo(edge: f32, n: u32) -> i32 {
    return i32(ceil(edge * f32(n) - 0.5));
}
fn litd_axis_hi(edge: f32, n: u32) -> i32 {
    return i32(floor(edge * f32(n) - 0.5));
}

// Conservative max nearest-depth over the instance's screen footprint, sampled at the
// coarsest mip whose texels span <= 1 per axis. Mirrors HiZPyramid::max_over_rect.
fn litd_hiz_max(i: u32) -> f32 {
    let rect = instance_bounds[i].rect;
    let bw = params.hiz_base_width;
    let bh = params.hiz_base_height;
    var x0 = litd_axis_lo(rect.x, bw);
    var x1 = litd_axis_hi(rect.z, bw);
    var y0 = litd_axis_lo(rect.y, bh);
    var y1 = litd_axis_hi(rect.w, bh);
    // Empty / out-of-range footprint -> nothing to occlude against.
    if (x1 < x0 || y1 < y0 || x1 < 0 || y1 < 0 || x0 >= i32(bw) || y0 >= i32(bh)) {
        return 1.0;
    }
    x0 = max(x0, 0);
    y0 = max(y0, 0);
    x1 = min(x1, i32(bw) - 1);
    y1 = min(y1, i32(bh) - 1);

    var level = 0u;
    loop {
        if (level + 1u >= params.hiz_level_count) { break; }
        let sx = (x1 >> level) - (x0 >> level);
        let sy = (y1 >> level) - (y0 >> level);
        if (sx <= 1 && sy <= 1) { break; }
        level = level + 1u;
    }

    let dim = hiz_level_dim[level];
    let off = hiz_level_offset[level];
    let lx0 = u32(min(x0 >> level, i32(dim.x) - 1));
    let lx1 = u32(min(x1 >> level, i32(dim.x) - 1));
    let ly0 = u32(min(y0 >> level, i32(dim.y) - 1));
    let ly1 = u32(min(y1 >> level, i32(dim.y) - 1));

    var m = -1.0;
    for (var ly = ly0; ly <= ly1; ly = ly + 1u) {
        for (var lx = lx0; lx <= lx1; lx = lx + 1u) {
            m = max(m, hiz_depth[off + ly * dim.x + lx]);
        }
    }
    return m;
}

@compute @workgroup_size(64)
fn litd_two_phase_cull(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= params.instance_count) {
        return;
    }
    if (!litd_frustum_visible(i)) {
        return;
    }
    // Instances drawn in phase 1 are already resolved; phase 2 only adds new survivors.
    if (previously_visible[i] != 0u) {
        return;
    }
    let hzb_on = (params.flags & 1u) != 0u;
    if (hzb_on) {
        let nearest = instance_bounds[i].min_depth.w;
        if (nearest > litd_hiz_max(i) + params.occlusion_bias) {
            return; // occluded -> skip
        }
    }
    // Newly disoccluded: append an indirect draw and bump the count buffer.
    let slot = atomicAdd(&draw_count.value, 1u);
    draw_commands[slot].index_count = params.index_count;
    draw_commands[slot].instance_count = 1u;
    draw_commands[slot].first_index = 0u;
    draw_commands[slot].base_vertex = 0;
    draw_commands[slot].first_instance = i;
}
