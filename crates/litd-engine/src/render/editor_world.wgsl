struct EditorWorldUniform {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    fog_color: vec4<f32>,
    params: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> world: EditorWorldUniform;
@group(0) @binding(1)
var base_color_texture: texture_2d<f32>;
@group(0) @binding(2)
var base_color_sampler: sampler;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color_emissive: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color_emissive: vec4<f32>,
};

@vertex
fn litd_editor_world_vs(input: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip_position = world.view_proj * vec4<f32>(input.position, 1.0);
    out.world_position = input.position;
    out.normal = normalize(input.normal);
    out.uv = input.uv;
    out.color_emissive = input.color_emissive;
    return out;
}

@fragment
fn litd_editor_world_fs(input: VertexOut) -> @location(0) vec4<f32> {
    let normal = normalize(input.normal);
    let to_light = normalize(-world.light_dir.xyz);
    let to_camera = normalize(world.camera_pos.xyz - input.world_position);
    let ndotl = max(dot(normal, to_light), 0.0);
    let half_vector = normalize(to_light + to_camera);
    let specular = pow(max(dot(normal, half_vector), 0.0), 42.0) * 0.22;
    let rim = pow(1.0 - clamp(dot(normal, to_camera), 0.0, 1.0), 2.0) * 0.32;
    let sampled_base = textureSample(base_color_texture, base_color_sampler, input.uv).rgb;
    let base = sampled_base * input.color_emissive.rgb;
    let emissive = input.color_emissive.a;
    var lit = base * (0.24 + ndotl * 0.82) + vec3<f32>(specular) + base * emissive * 2.4;
    lit += vec3<f32>(0.08, 0.18, 0.26) * rim;

    let distance = length(world.camera_pos.xyz - input.world_position);
    let fog_start = world.params.x;
    let fog_range = world.params.y;
    let fog_max = world.params.z;
    let fog = clamp((distance - fog_start) / fog_range, 0.0, fog_max);
    lit = mix(lit, world.fog_color.rgb, fog);

    let exposure = world.params.w;
    lit = vec3<f32>(1.0) - exp(-lit * exposure);
    return vec4<f32>(pow(clamp(lit, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2)), 1.0);
}
