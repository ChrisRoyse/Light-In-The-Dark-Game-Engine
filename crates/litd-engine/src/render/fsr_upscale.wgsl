// FSR 3.1-class temporal upscaler -- WGSL mirror of the CPU reference in
// fsr_upscale*.rs. EASU + RCAS are faithful to AMD FidelityFX ffx_fsr1.h
// (GPUOpen, MIT); the temporal reproject/rectify follows the GPUOpen FSR2
// technique. All passes run in linear HDR ahead of tonemap.

struct FsrUniform {
    // x,y = display size; z,w = render size.
    dims: vec4<u32>,
    // x = sharpness, y = feedback, z = reactive, w = jitter phase count.
    params: vec4<f32>,
};

@group(0) @binding(0) var fsr_source_tex: texture_2d<f32>;   // render-res color
@group(0) @binding(1) var fsr_history_tex: texture_2d<f32>;  // display-res history
@group(0) @binding(2) var fsr_motion_tex: texture_2d<f32>;   // display-res motion (rg = uv)
@group(0) @binding(3) var<uniform> fsr_settings: FsrUniform;

struct FsrVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn litd_fsr_fullscreen_vs(@builtin(vertex_index) vertex_index: u32) -> FsrVertex {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(3.0, 1.0),
    );
    let p = positions[vertex_index];
    var out: FsrVertex;
    out.position = vec4<f32>(p, 0.0, 1.0);
    out.uv = p * 0.5 + vec2<f32>(0.5);
    return out;
}

fn litd_fsr_rcp(x: f32) -> f32 {
    if (abs(x) <= 1.0e-6) { return 0.0; }
    return 1.0 / x;
}

fn litd_fsr_luma2(c: vec3<f32>) -> f32 {
    return c.b * 0.5 + (c.r * 0.5 + c.g);
}

fn litd_fsr_render_dims() -> vec2<i32> {
    return vec2<i32>(i32(fsr_settings.dims.z), i32(fsr_settings.dims.w));
}

fn litd_fsr_display_dims() -> vec2<i32> {
    return vec2<i32>(i32(fsr_settings.dims.x), i32(fsr_settings.dims.y));
}

fn litd_fsr_load_source(coord: vec2<i32>) -> vec3<f32> {
    let clamped = clamp(coord, vec2<i32>(0), litd_fsr_render_dims() - vec2<i32>(1));
    return textureLoad(fsr_source_tex, clamped, 0).rgb;
}

// EASU direction/length accumulation for one bilinear sub-quad corner.
// l = (a, b, c, d, e) lumas of the '+' stencil (c = centre).
fn litd_fsr_easu_set(dir: ptr<function, vec2<f32>>, len: ptr<function, f32>, w: f32, l: array<f32, 5>) {
    let a = l[0]; let b = l[1]; let c = l[2]; let d = l[3]; let e = l[4];
    let dc = d - c;
    let cb = c - b;
    let len_x = litd_fsr_rcp(max(abs(dc), abs(cb)));
    let dir_x = d - b;
    (*dir).x = (*dir).x + dir_x * w;
    var lx = clamp(abs(dir_x) * len_x, 0.0, 1.0);
    lx = lx * lx;
    *len = *len + lx * w;
    let ec = e - c;
    let ca = c - a;
    let len_y = litd_fsr_rcp(max(abs(ec), abs(ca)));
    let dir_y = e - a;
    (*dir).y = (*dir).y + dir_y * w;
    var ly = clamp(abs(dir_y) * len_y, 0.0, 1.0);
    ly = ly * ly;
    *len = *len + ly * w;
}

// EASU Lanczos(2)-approximation window applied to one colour tap.
fn litd_fsr_easu_tap(
    ac: ptr<function, vec3<f32>>,
    aw: ptr<function, f32>,
    off: vec2<f32>,
    dir: vec2<f32>,
    len2: vec2<f32>,
    lob: f32,
    clp: f32,
    c: vec3<f32>,
) {
    var v = vec2<f32>(off.x * dir.x + off.y * dir.y, off.x * -dir.y + off.y * dir.x);
    v = v * len2;
    var d2 = v.x * v.x + v.y * v.y;
    d2 = min(d2, clp);
    var wb = 2.0 / 5.0 * d2 - 1.0;
    var wa = lob * d2 - 1.0;
    wb = wb * wb;
    wa = wa * wa;
    wb = 25.0 / 16.0 * wb - (25.0 / 16.0 - 1.0);
    let w = wb * wa;
    *ac = *ac + c * w;
    *aw = *aw + w;
}

// EASU reconstruct one display pixel from source-texel coordinate sf.
fn litd_fsr_easu(sf: vec2<f32>) -> vec3<f32> {
    let base = floor(sf);
    let pp = sf - base;
    let ib = vec2<i32>(base);
    let b = litd_fsr_load_source(ib + vec2<i32>(0, -1));
    let c = litd_fsr_load_source(ib + vec2<i32>(1, -1));
    let e = litd_fsr_load_source(ib + vec2<i32>(-1, 0));
    let f = litd_fsr_load_source(ib + vec2<i32>(0, 0));
    let g = litd_fsr_load_source(ib + vec2<i32>(1, 0));
    let h = litd_fsr_load_source(ib + vec2<i32>(2, 0));
    let i = litd_fsr_load_source(ib + vec2<i32>(-1, 1));
    let j = litd_fsr_load_source(ib + vec2<i32>(0, 1));
    let k = litd_fsr_load_source(ib + vec2<i32>(1, 1));
    let l = litd_fsr_load_source(ib + vec2<i32>(2, 1));
    let n = litd_fsr_load_source(ib + vec2<i32>(0, 2));
    let o = litd_fsr_load_source(ib + vec2<i32>(1, 2));

    let bl = litd_fsr_luma2(b); let cl = litd_fsr_luma2(c);
    let el = litd_fsr_luma2(e); let fl = litd_fsr_luma2(f);
    let gl = litd_fsr_luma2(g); let hl = litd_fsr_luma2(h);
    let il = litd_fsr_luma2(i); let jl = litd_fsr_luma2(j);
    let kl = litd_fsr_luma2(k); let ll = litd_fsr_luma2(l);
    let nl = litd_fsr_luma2(n); let ol = litd_fsr_luma2(o);

    var dir = vec2<f32>(0.0);
    var len = 0.0;
    let w00 = (1.0 - pp.x) * (1.0 - pp.y);
    let w10 = pp.x * (1.0 - pp.y);
    let w01 = (1.0 - pp.x) * pp.y;
    let w11 = pp.x * pp.y;
    litd_fsr_easu_set(&dir, &len, w00, array<f32, 5>(bl, el, fl, gl, jl));
    litd_fsr_easu_set(&dir, &len, w10, array<f32, 5>(cl, fl, gl, hl, kl));
    litd_fsr_easu_set(&dir, &len, w01, array<f32, 5>(fl, il, jl, kl, nl));
    litd_fsr_easu_set(&dir, &len, w11, array<f32, 5>(gl, jl, kl, ll, ol));

    let dir_r0 = dir.x * dir.x + dir.y * dir.y;
    let zro = dir_r0 < 1.0 / 32768.0;
    var dir_r = 1.0;
    if (!zro) { dir_r = inverseSqrt(dir_r0); }
    if (zro) { dir = vec2<f32>(1.0, 0.0); }
    dir = dir * dir_r;
    var len_s = len * 0.5;
    len_s = len_s * len_s;
    let stretch = (dir.x * dir.x + dir.y * dir.y) * litd_fsr_rcp(max(abs(dir.x), abs(dir.y)));
    let len2 = vec2<f32>(1.0 + (stretch - 1.0) * len_s, 1.0 + (-0.5) * len_s);
    let lob = 0.5 + ((1.0 / 4.0 - 0.04) - 0.5) * len_s;
    let clp = litd_fsr_rcp(lob);

    var min4 = min(min(f, g), min(j, k));
    var max4 = max(max(f, g), max(j, k));

    var ac = vec3<f32>(0.0);
    var aw = 0.0;
    litd_fsr_easu_tap(&ac, &aw, vec2<f32>(0.0, -1.0) - pp, dir, len2, lob, clp, b);
    litd_fsr_easu_tap(&ac, &aw, vec2<f32>(1.0, -1.0) - pp, dir, len2, lob, clp, c);
    litd_fsr_easu_tap(&ac, &aw, vec2<f32>(-1.0, 1.0) - pp, dir, len2, lob, clp, i);
    litd_fsr_easu_tap(&ac, &aw, vec2<f32>(0.0, 1.0) - pp, dir, len2, lob, clp, j);
    litd_fsr_easu_tap(&ac, &aw, vec2<f32>(0.0, 0.0) - pp, dir, len2, lob, clp, f);
    litd_fsr_easu_tap(&ac, &aw, vec2<f32>(-1.0, 0.0) - pp, dir, len2, lob, clp, e);
    litd_fsr_easu_tap(&ac, &aw, vec2<f32>(1.0, 1.0) - pp, dir, len2, lob, clp, k);
    litd_fsr_easu_tap(&ac, &aw, vec2<f32>(2.0, 1.0) - pp, dir, len2, lob, clp, l);
    litd_fsr_easu_tap(&ac, &aw, vec2<f32>(2.0, 0.0) - pp, dir, len2, lob, clp, h);
    litd_fsr_easu_tap(&ac, &aw, vec2<f32>(1.0, 0.0) - pp, dir, len2, lob, clp, g);
    litd_fsr_easu_tap(&ac, &aw, vec2<f32>(1.0, 2.0) - pp, dir, len2, lob, clp, o);
    litd_fsr_easu_tap(&ac, &aw, vec2<f32>(0.0, 2.0) - pp, dir, len2, lob, clp, n);

    let pix = ac * litd_fsr_rcp(aw);
    return min(max4, max(min4, pix));
}

@fragment
fn litd_fsr_easu_fs(input: FsrVertex) -> @location(0) vec4<f32> {
    let disp = vec2<f32>(litd_fsr_display_dims());
    let rnd = vec2<f32>(litd_fsr_render_dims());
    let out_coord = floor(input.uv * disp);
    let sf = (out_coord + vec2<f32>(0.5)) * (rnd / disp) - vec2<f32>(0.5);
    return vec4<f32>(litd_fsr_easu(sf), 1.0);
}

// RCAS -- robust contrast adaptive sharpening (ffx_fsr1.h FsrRcasF).
fn litd_fsr_rcas(e: vec3<f32>, b: vec3<f32>, d: vec3<f32>, f: vec3<f32>, h: vec3<f32>, sharpness: f32) -> vec3<f32> {
    let bl = litd_fsr_luma2(b);
    let dl = litd_fsr_luma2(d);
    let el = litd_fsr_luma2(e);
    let fl = litd_fsr_luma2(f);
    let hl = litd_fsr_luma2(h);
    var nz = 0.25 * bl + 0.25 * dl + 0.25 * fl + 0.25 * hl - el;
    let rng = max(max(max(bl, dl), max(el, fl)), hl) - min(min(min(bl, dl), min(el, fl)), hl);
    nz = clamp(abs(nz) * litd_fsr_rcp(rng), 0.0, 1.0);
    nz = -0.5 * nz + 1.0;
    let mn4 = min(min(b, d), min(f, h));
    let mx4 = max(max(b, d), max(f, h));
    let limit = 0.25 - 1.0 / 16.0;
    let hit_min = min(mn4, e) * vec3<f32>(litd_fsr_rcp(4.0 * mx4.x), litd_fsr_rcp(4.0 * mx4.y), litd_fsr_rcp(4.0 * mx4.z));
    let hit_max = (vec3<f32>(1.0) - max(mx4, e)) * vec3<f32>(litd_fsr_rcp(4.0 * mn4.x - 4.0), litd_fsr_rcp(4.0 * mn4.y - 4.0), litd_fsr_rcp(4.0 * mn4.z - 4.0));
    let lobe_c = max(-hit_min, hit_max);
    var lobe = max(-limit, min(max(max(lobe_c.x, lobe_c.y), lobe_c.z), 0.0)) * sharpness;
    lobe = lobe * nz;
    let rcp_l = litd_fsr_rcp(4.0 * lobe + 1.0);
    return (lobe * b + lobe * d + lobe * h + lobe * f + e) * rcp_l;
}

// YCoCg used by history rectification.
fn litd_fsr_ycocg_from_rgb(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(0.25 * c.r + 0.5 * c.g + 0.25 * c.b, 0.5 * c.r - 0.5 * c.b, -0.25 * c.r + 0.5 * c.g - 0.25 * c.b);
}

fn litd_fsr_ycocg_to_rgb(c: vec3<f32>) -> vec3<f32> {
    let tmp = c.x - c.z;
    return max(vec3<f32>(0.0), vec3<f32>(tmp + c.y, c.x + c.z, tmp - c.y));
}

// FSR2-class temporal reproject + rectify at display resolution.
fn litd_fsr_reproject(coord: vec2<i32>, current: vec3<f32>, feedback: f32, reactive: f32) -> vec3<f32> {
    let disp = litd_fsr_display_dims();
    let uv = (vec2<f32>(coord) + vec2<f32>(0.5)) / vec2<f32>(disp);
    let mv = textureLoad(fsr_motion_tex, clamp(coord, vec2<i32>(0), disp - vec2<i32>(1)), 0).rg;
    let huv = uv + mv;
    if (huv.x < 0.0 || huv.x > 1.0 || huv.y < 0.0 || huv.y > 1.0) {
        return current;
    }
    let hcoord = clamp(vec2<i32>(huv * vec2<f32>(disp)), vec2<i32>(0), disp - vec2<i32>(1));
    let hist = textureLoad(fsr_history_tex, hcoord, 0).rgb;
    var mn = vec3<f32>(1.0e9);
    var mx = vec3<f32>(-1.0e9);
    for (var dy = -1; dy <= 1; dy = dy + 1) {
        for (var dx = -1; dx <= 1; dx = dx + 1) {
            let s = litd_fsr_ycocg_from_rgb(textureLoad(fsr_source_tex, clamp(coord + vec2<i32>(dx, dy), vec2<i32>(0), disp - vec2<i32>(1)), 0).rgb);
            mn = min(mn, s);
            mx = max(mx, s);
        }
    }
    let hist_clamped = litd_fsr_ycocg_to_rgb(clamp(litd_fsr_ycocg_from_rgb(hist), mn, mx));
    let weight = feedback * (1.0 - reactive);
    return mix(current, hist_clamped, weight);
}
