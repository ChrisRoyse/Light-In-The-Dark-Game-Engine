const LIGHT_KIND_DIRECTIONAL: u32 = 0u;
const LIGHT_KIND_POINT: u32 = 1u;
const LIGHT_KIND_SPOT: u32 = 2u;

struct ClusterParams {
    cluster_count: u32,
    light_count: u32,
    max_lights_per_cluster: u32,
    _pad0: u32,
};

struct ClusterBounds {
    min_pad: vec4<f32>,
    max_pad: vec4<f32>,
};

struct LightRecord {
    position_radius: vec4<f32>,
    direction_kind: vec4<f32>,
    color_intensity: vec4<f32>,
    spot_angles: vec4<f32>,
};

struct ClusterHeader {
    offset_count_clipped_pad: vec4<u32>,
};

@group(0) @binding(0) var<uniform> params: ClusterParams;
@group(0) @binding(1) var<storage, read> clusters: array<ClusterBounds>;
@group(0) @binding(2) var<storage, read> lights: array<LightRecord>;
@group(0) @binding(3) var<storage, read_write> headers: array<ClusterHeader>;
@group(0) @binding(4) var<storage, read_write> light_indices: array<u32>;

fn litd_sphere_intersects_cluster(center: vec3<f32>, radius: f32, bounds: ClusterBounds) -> bool {
    let closest = clamp(center, bounds.min_pad.xyz, bounds.max_pad.xyz);
    let delta = center - closest;
    return dot(delta, delta) <= radius * radius;
}

@compute @workgroup_size(64)
fn litd_cluster_lights(@builtin(global_invocation_id) global_id: vec3<u32>) {
    let cluster_index = global_id.x;
    if (cluster_index >= params.cluster_count) {
        return;
    }

    let bounds = clusters[cluster_index];
    let base_offset = cluster_index * params.max_lights_per_cluster;
    var accepted = 0u;
    var clipped = 0u;

    for (var light_index = 0u; light_index < params.light_count; light_index = light_index + 1u) {
        let light = lights[light_index];
        let kind = u32(light.direction_kind.w);
        if (kind == LIGHT_KIND_DIRECTIONAL) {
            continue;
        }

        if (kind == LIGHT_KIND_POINT || kind == LIGHT_KIND_SPOT) {
            let inside = litd_sphere_intersects_cluster(
                light.position_radius.xyz,
                light.position_radius.w,
                bounds,
            );
            if (inside && accepted < params.max_lights_per_cluster) {
                light_indices[base_offset + accepted] = light_index;
                accepted = accepted + 1u;
            } else if (inside) {
                clipped = clipped + 1u;
            }
        }
    }

    headers[cluster_index].offset_count_clipped_pad =
        vec4<u32>(base_offset, accepted, clipped, 0u);
}
