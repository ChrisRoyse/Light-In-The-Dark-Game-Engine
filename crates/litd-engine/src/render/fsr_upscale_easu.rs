//! EASU -- Edge Adaptive Spatial Upsampling.
//!
//! Faithful CPU reference of AMD FidelityFX `FsrEasuF` (ffx_fsr1.h, GPUOpen,
//! MIT): a directionally + anisotropically adaptive radial Lanczos(2)
//! approximation over a 12-tap neighbourhood, with min/max deringing. The WGSL
//! entry `litd_fsr_easu_*` in `fsr_upscale.wgsl` mirrors this exactly.
//!
//! Tap layout around the source anchor `f` (integer floor of the mapped source
//! position), matching the header:
//! ```text
//!         b(0,-1) c(1,-1)
//! e(-1,0) f(0, 0) g(1, 0) h(2,0)
//! i(-1,1) j(0, 1) k(1, 1) l(2,1)
//!         n(0, 2) o(1, 2)
//! ```

use super::fsr_upscale_image::FsrImage;

/// Approximate reciprocal with a divide-by-zero guard (`APrxLoRcpF1`).
fn rcp(x: f32) -> f32 {
    if x.abs() <= 1.0e-6 { 0.0 } else { 1.0 / x }
}

fn sat(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// Simple approximate luma "times two" used by EASU feature detection.
fn luma2(c: [f32; 3]) -> f32 {
    c[2] * 0.5 + (c[0] * 0.5 + c[1])
}

/// Accumulate edge direction and length from one bilinear sub-quad corner.
/// `l` = [a, b, c, d, e] lumas of the '+' stencil (c is the centre).
fn easu_set(dir: &mut [f32; 2], len: &mut f32, pp: [f32; 2], w: f32, l: [f32; 5]) {
    let (a, b, c, d, e) = (l[0], l[1], l[2], l[3], l[4]);
    // Horizontal.
    let dc = d - c;
    let cb = c - b;
    let len_x = rcp(dc.abs().max(cb.abs()));
    let dir_x = d - b;
    dir[0] += dir_x * w;
    let mut lx = sat(dir_x.abs() * len_x);
    lx *= lx;
    *len += lx * w;
    // Vertical.
    let ec = e - c;
    let ca = c - a;
    let len_y = rcp(ec.abs().max(ca.abs()));
    let dir_y = e - a;
    dir[1] += dir_y * w;
    let mut ly = sat(dir_y.abs() * len_y);
    ly *= ly;
    *len += ly * w;
    let _ = pp;
}

/// Lanczos(2)-approximation window applied to one colour tap.
// Mirrors AMD `FsrEasuTapF`: accumulator, weight, offset, edge direction,
// anisotropic length, lobe, clip, and colour are all distinct inputs to the
// kernel; the arity lint does not improve this faithful port.
#[allow(clippy::too_many_arguments)]
fn easu_tap(
    ac: &mut [f32; 3],
    aw: &mut f32,
    off: [f32; 2],
    dir: [f32; 2],
    len2: [f32; 2],
    lob: f32,
    clp: f32,
    c: [f32; 3],
) {
    // Rotate offset into the edge frame and scale anisotropically.
    let mut vx = off[0] * dir[0] + off[1] * dir[1];
    let mut vy = off[0] * -dir[1] + off[1] * dir[0];
    vx *= len2[0];
    vy *= len2[1];
    let mut d2 = vx * vx + vy * vy;
    d2 = d2.min(clp);
    let mut wb = 2.0 / 5.0 * d2 - 1.0;
    let mut wa = lob * d2 - 1.0;
    wb *= wb;
    wa *= wa;
    wb = 25.0 / 16.0 * wb - (25.0 / 16.0 - 1.0);
    let w = wb * wa;
    ac[0] += c[0] * w;
    ac[1] += c[1] * w;
    ac[2] += c[2] * w;
    *aw += w;
}

/// Reconstruct one display pixel from the source at continuous coordinate
/// (`sfx`, `sfy`) in source-texel space (integer addresses texel centres).
fn easu_pixel(src: &FsrImage, sfx: f32, sfy: f32) -> [f32; 3] {
    let bx = sfx.floor();
    let by = sfy.floor();
    let pp = [sfx - bx, sfy - by];
    let ix = bx as i32;
    let iy = by as i32;
    let at = |dx: i32, dy: i32| src.load(ix + dx, iy + dy);

    // Twelve colour taps.
    let b = at(0, -1);
    let c = at(1, -1);
    let e = at(-1, 0);
    let f = at(0, 0);
    let g = at(1, 0);
    let h = at(2, 0);
    let i = at(-1, 1);
    let j = at(0, 1);
    let k = at(1, 1);
    let l = at(2, 1);
    let n = at(0, 2);
    let o = at(1, 2);

    let (bl, cl) = (luma2(b), luma2(c));
    let (el, fl, gl, hl) = (luma2(e), luma2(f), luma2(g), luma2(h));
    let (il, jl, kl, ll) = (luma2(i), luma2(j), luma2(k), luma2(l));
    let (nl, ol) = (luma2(n), luma2(o));

    // Accumulate direction / length over the four bilinear sub-quads.
    let mut dir = [0.0f32; 2];
    let mut len = 0.0f32;
    let w00 = (1.0 - pp[0]) * (1.0 - pp[1]);
    let w10 = pp[0] * (1.0 - pp[1]);
    let w01 = (1.0 - pp[0]) * pp[1];
    let w11 = pp[0] * pp[1];
    easu_set(&mut dir, &mut len, pp, w00, [bl, el, fl, gl, jl]);
    easu_set(&mut dir, &mut len, pp, w10, [cl, fl, gl, hl, kl]);
    easu_set(&mut dir, &mut len, pp, w01, [fl, il, jl, kl, nl]);
    easu_set(&mut dir, &mut len, pp, w11, [gl, jl, kl, ll, ol]);

    // Normalise direction and shape length.
    let dir_r0 = dir[0] * dir[0] + dir[1] * dir[1];
    let zro = dir_r0 < 1.0 / 32768.0;
    let dir_r = if zro { 1.0 } else { 1.0 / dir_r0.sqrt() };
    if zro {
        dir[0] = 1.0;
        dir[1] = 0.0;
    }
    dir[0] *= dir_r;
    dir[1] *= dir_r;
    let mut len_s = len * 0.5;
    len_s *= len_s;
    let stretch = (dir[0] * dir[0] + dir[1] * dir[1]) * rcp(dir[0].abs().max(dir[1].abs()));
    let len2 = [1.0 + (stretch - 1.0) * len_s, 1.0 + (-0.5) * len_s];
    let lob = 0.5 + ((1.0 / 4.0 - 0.04) - 0.5) * len_s;
    let clp = rcp(lob);

    // Deringing bounds from the four nearest (f, g, j, k).
    let mut min4 = f;
    let mut max4 = f;
    for c in [g, j, k] {
        for ch in 0..3 {
            min4[ch] = min4[ch].min(c[ch]);
            max4[ch] = max4[ch].max(c[ch]);
        }
    }

    let mut ac = [0.0f32; 3];
    let mut aw = 0.0f32;
    let taps: [([f32; 2], [f32; 3]); 12] = [
        ([0.0, -1.0], b),
        ([1.0, -1.0], c),
        ([-1.0, 1.0], i),
        ([0.0, 1.0], j),
        ([0.0, 0.0], f),
        ([-1.0, 0.0], e),
        ([1.0, 1.0], k),
        ([2.0, 1.0], l),
        ([2.0, 0.0], h),
        ([1.0, 0.0], g),
        ([1.0, 2.0], o),
        ([0.0, 2.0], n),
    ];
    for (off, color) in taps {
        let rel = [off[0] - pp[0], off[1] - pp[1]];
        easu_tap(&mut ac, &mut aw, rel, dir, len2, lob, clp, color);
    }

    let inv = rcp(aw);
    let mut out = [0.0f32; 3];
    for ch in 0..3 {
        let v = ac[ch] * inv;
        out[ch] = max4[ch].min(min4[ch].max(v));
    }
    out
}

/// Upscale `src` to `out_w` x `out_h` using EASU.
pub fn easu_upscale(src: &FsrImage, out_w: u32, out_h: u32) -> FsrImage {
    let rw = src.width() as f32;
    let rh = src.height() as f32;
    let sx = rw / out_w as f32;
    let sy = rh / out_h as f32;
    let mut pixels = vec![[0.0f32; 3]; out_w as usize * out_h as usize];
    for oy in 0..out_h {
        for ox in 0..out_w {
            // Map output pixel centre to source-texel space.
            let sfx = (ox as f32 + 0.5) * sx - 0.5;
            let sfy = (oy as f32 + 0.5) * sy - 0.5;
            pixels[oy as usize * out_w as usize + ox as usize] = easu_pixel(src, sfx, sfy);
        }
    }
    // Reconstruction always yields valid finite pixels for finite input.
    FsrImage::new(out_w, out_h, pixels).expect("easu output is well-formed")
}
