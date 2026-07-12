// Concealment VFX vocabulary shaders (issue #1627, stealth epic #1597).
//
// One WGSL module, one fragment entry per concealment visual state. The Rust
// `concealment` module selects the entry point + variant + parameter block per
// `ConcealmentVfxState`; gameplay drives the effect purely through the params
// uniform (state id + scalar/color params), so no per-frame allocation or
// shader recompilation is required to animate an effect.
//
// Bind group layout (shared by every state, mirrors the stylized preset layout):
//   group(0) binding(0)  camera view-projection uniform
//   group(1) binding(0)  concealment sampled texture (scene grab / terrain
//                        albedo / tiling noise atlas depending on the pass)
//   group(1) binding(1)  linear sampler for the above
//   group(2) binding(0)  per-effect parameter uniform
//
// Quality tiers are driven by scalar params (e.g. chroma amount == 0 on LOW)
// rather than preprocessor defines, so this single source compiles as-is while
// the Rust side still enumerates QUALITY LOW/HIGH pipeline variants for min-spec
// scaling (#928).

struct LitdConcealCamera {
    view_proj: mat4x4<f32>,
};

struct LitdConcealParams {
    // Primary / secondary tint colors (rim, fog, terrain tint, ...).
    primary_color: vec4<f32>,
    secondary_color: vec4<f32>,
    // Packed scalar params. Meaning is per-state and documented in the Rust
    // parameter templates; x/y/z/w and a second vec4 give up to 8 scalars.
    params0: vec4<f32>,
    params1: vec4<f32>,
};

@group(0) @binding(0) var<uniform> litd_conceal_camera: LitdConcealCamera;
@group(1) @binding(0) var litd_conceal_tex: texture_2d<f32>;
@group(1) @binding(1) var litd_conceal_sampler: sampler;
@group(2) @binding(0) var<uniform> litd_conceal_params: LitdConcealParams;

struct LitdConcealVertexIn {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) normal: vec3<f32>,
};

struct LitdConcealVertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) normal: vec3<f32>,
};

@vertex
fn litd_conceal_vs(input: LitdConcealVertexIn) -> LitdConcealVertexOut {
    var out: LitdConcealVertexOut;
    out.position = litd_conceal_camera.view_proj * vec4<f32>(input.position, 1.0);
    out.uv = input.uv;
    out.normal = normalize(input.normal);
    return out;
}

// Cheap view-independent fresnel proxy: rim brightens where the surface normal
// turns away from a fixed forward view. Used to feather volumetric edges and to
// concentrate rim outlines on silhouettes without a real view vector.
fn litd_conceal_fresnel(normal: vec3<f32>) -> f32 {
    let facing = clamp(dot(normalize(normal), vec3<f32>(0.0, 0.0, 1.0)), 0.0, 1.0);
    return pow(1.0 - facing, 3.0);
}

fn litd_conceal_sample(uv: vec2<f32>) -> vec4<f32> {
    return textureSample(litd_conceal_tex, litd_conceal_sampler, uv);
}

fn litd_conceal_luma(color: vec3<f32>) -> f32 {
    return dot(color, vec3<f32>(0.299, 0.587, 0.114));
}

// 1. Camouflage blend: cross-fade the entity albedo toward the local terrain
//    albedo sampled from the concealment texture (ghillie effect). LOD-stable
//    because the blend is a single mip-agnostic sample.
@fragment
fn litd_conceal_camouflage_fs(input: LitdConcealVertexOut) -> @location(0) vec4<f32> {
    let terrain = litd_conceal_sample(input.uv).rgb * litd_conceal_params.secondary_color.rgb;
    let blend = clamp(litd_conceal_params.params0.x, 0.0, 1.0);
    let body = litd_conceal_params.primary_color.rgb;
    let rim = litd_conceal_fresnel(input.normal) * (1.0 - blend) * 0.4;
    let color = mix(body, terrain, blend) + vec3<f32>(rim);
    return vec4<f32>(color, litd_conceal_params.primary_color.a);
}

// 2. Detected shimmer: grab-pass screen-space refraction for observers WITH
//    detect-invis. The concealment texture is the captured background; we offset
//    its UV by an animated heat-haze turbulence, add an optional chromatic split
//    (HIGH tier only, driven by params0.z), and a faint fresnel rim so the
//    entity reads as clearly present, clearly detected — not full fidelity.
@fragment
fn litd_conceal_shimmer_fs(input: LitdConcealVertexOut) -> @location(0) vec4<f32> {
    let distortion = litd_conceal_params.params0.x;
    let phase = litd_conceal_params.params0.y;
    let chroma = litd_conceal_params.params0.z;
    let wobble = vec2<f32>(
        sin(input.uv.y * 26.0 + phase),
        cos(input.uv.x * 22.0 + phase * 1.3),
    ) * distortion;
    let base_uv = input.uv + wobble;
    let r = litd_conceal_sample(base_uv + vec2<f32>(chroma, 0.0)).r;
    let g = litd_conceal_sample(base_uv).g;
    let b = litd_conceal_sample(base_uv - vec2<f32>(chroma, 0.0)).b;
    let rim = litd_conceal_fresnel(input.normal) * litd_conceal_params.primary_color.rgb;
    return vec4<f32>(vec3<f32>(r, g, b) + rim, 1.0);
}

// 3. Duo dimension flatten: the caster is scaled paper-thin on one axis CPU-side
//    and kept edge-on. This fragment desaturates the sliver and paints a
//    hair-thin bright specular line down the visible seam (uv.x ~ 0.5).
@fragment
fn litd_conceal_duodimension_fs(input: LitdConcealVertexOut) -> @location(0) vec4<f32> {
    let desat = clamp(litd_conceal_params.params0.x, 0.0, 1.0);
    let thinness = max(litd_conceal_params.params0.y, 0.001);
    let seam = 1.0 - smoothstep(0.0, thinness, abs(input.uv.x - 0.5));
    let luma = litd_conceal_luma(litd_conceal_params.primary_color.rgb);
    let flat_color = mix(litd_conceal_params.primary_color.rgb, vec3<f32>(luma), desat);
    let line = litd_conceal_params.secondary_color.rgb * seam;
    return vec4<f32>(flat_color * (1.0 - seam) + line, litd_conceal_params.primary_color.a * seam);
}

// 4. Faerie fire outline: persistent rim light drawn in a stencil-masked pass so
//    the silhouette glows THROUGH occluders and darkness for every observer. The
//    Rust pass writes the entity to stencil, then re-draws with depth test
//    disabled where stencil==ref, running this fragment to emit the rim color.
@fragment
fn litd_conceal_faerie_fire_fs(input: LitdConcealVertexOut) -> @location(0) vec4<f32> {
    let pulse = 0.7 + 0.3 * sin(litd_conceal_params.params0.y);
    let rim = litd_conceal_fresnel(input.normal);
    let intensity = litd_conceal_params.params0.x * pulse;
    let edge = max(rim, 0.25);
    return vec4<f32>(litd_conceal_params.primary_color.rgb * intensity, edge);
}

// 5. Faerie fog burst: cheap fake volumetric — a camera-facing billboard shell
//    with an inverted-fresnel soft edge and scrolling noise, additively blended.
//    No raymarch: bounded overdraw = the billboard footprint only.
@fragment
fn litd_conceal_faerie_fog_fs(input: LitdConcealVertexOut) -> @location(0) vec4<f32> {
    let density = clamp(litd_conceal_params.params0.x, 0.0, 1.0);
    let scroll = litd_conceal_params.params0.y;
    let noise = litd_conceal_sample(input.uv + vec2<f32>(scroll, scroll * 0.5)).r;
    let radial = 1.0 - smoothstep(0.2, 0.5, distance(input.uv, vec2<f32>(0.5, 0.5)));
    let edge = 1.0 - litd_conceal_fresnel(input.normal);
    let alpha = density * radial * edge * (0.5 + 0.5 * noise);
    return vec4<f32>(litd_conceal_params.primary_color.rgb * alpha, alpha);
}

// 6. Treeform swap: the model is swapped to a biome tree; this fragment drives
//    the grow-in / grow-out by a dissolve threshold over the noise texture, with
//    a lit bark-tinted edge band.
@fragment
fn litd_conceal_treeform_fs(input: LitdConcealVertexOut) -> @location(0) vec4<f32> {
    let progress = clamp(litd_conceal_params.params0.x, 0.0, 1.0);
    let edge_width = max(litd_conceal_params.params0.y, 0.0001);
    let noise = litd_conceal_sample(input.uv).r;
    let reveal = step(noise, progress);
    let edge = smoothstep(progress - edge_width, progress, noise) * reveal;
    let bark = mix(litd_conceal_params.primary_color.rgb, litd_conceal_params.secondary_color.rgb, edge);
    return vec4<f32>(bark, reveal);
}

// 7. Denial volume (smoke / dust / blindness cloud): same cheap billboard
//    volumetric as faerie fog but tuned for opaque vision-denial — higher
//    density, turbulent scroll, inverted-fresnel feathered edges.
@fragment
fn litd_conceal_denial_fs(input: LitdConcealVertexOut) -> @location(0) vec4<f32> {
    let density = clamp(litd_conceal_params.params0.x, 0.0, 1.0);
    let turbulence = litd_conceal_params.params0.y;
    let n0 = litd_conceal_sample(input.uv + vec2<f32>(turbulence, 0.0)).r;
    let n1 = litd_conceal_sample(input.uv * 1.7 - vec2<f32>(0.0, turbulence)).r;
    let cloud = clamp(n0 * 0.6 + n1 * 0.4, 0.0, 1.0);
    let feather = 1.0 - litd_conceal_fresnel(input.normal);
    let alpha = density * cloud * feather;
    return vec4<f32>(litd_conceal_params.primary_color.rgb, alpha);
}

// 8. Materialize / de-materialize: invis apply/break transition. A dissolve
//    sweep with a bright leading edge; progress 0 = gone, 1 = solid.
@fragment
fn litd_conceal_materialize_fs(input: LitdConcealVertexOut) -> @location(0) vec4<f32> {
    let progress = clamp(litd_conceal_params.params0.x, 0.0, 1.0);
    let edge_width = max(litd_conceal_params.params0.y, 0.0001);
    let noise = litd_conceal_sample(input.uv).r;
    let solid = step(noise, progress);
    let spark = smoothstep(progress - edge_width, progress, noise) * (1.0 - solid + edge_width);
    let body = litd_conceal_params.primary_color.rgb * solid;
    let edge = litd_conceal_params.secondary_color.rgb * spark;
    return vec4<f32>(body + edge, max(solid, spark));
}

// 9. Shadow crouch darken: hide crouch-into-shadow. Darken the entity toward an
//    ambient tint so it sinks into cover; no extra passes, one mix.
@fragment
fn litd_conceal_shadow_crouch_fs(input: LitdConcealVertexOut) -> @location(0) vec4<f32> {
    let darken = clamp(litd_conceal_params.params0.x, 0.0, 1.0);
    let color = mix(litd_conceal_params.primary_color.rgb, litd_conceal_params.secondary_color.rgb, darken);
    return vec4<f32>(color, litd_conceal_params.primary_color.a);
}

// 10. Track trail: decal quads for footprints / bent grass with age tinting.
//     imprint mask from the noise texture, alpha fades with age (params0.x).
@fragment
fn litd_conceal_track_trail_fs(input: LitdConcealVertexOut) -> @location(0) vec4<f32> {
    let age = clamp(litd_conceal_params.params0.x, 0.0, 1.0);
    let imprint = litd_conceal_sample(input.uv).r;
    let mask = smoothstep(0.35, 0.65, imprint);
    let tint = mix(litd_conceal_params.primary_color.rgb, litd_conceal_params.secondary_color.rgb, age);
    let alpha = mask * (1.0 - age);
    return vec4<f32>(tint, alpha);
}
