//! RCAS -- Robust Contrast Adaptive Sharpening.
//!
//! Faithful CPU reference of AMD FidelityFX `FsrRcasF` (ffx_fsr1.h, GPUOpen,
//! MIT): a non-scaling sharpening pass applied after EASU. Uses a minimal 3x3
//! cross neighbourhood (b top, d left, e centre, f right, h bottom), a
//! per-channel peak-limited lobe, and a luminance noise limiter. Mirrored by
//! `litd_fsr_rcas` in `fsr_upscale.wgsl`.

use super::fsr_upscale_image::FsrImage;

/// RCAS hard lobe clamp constant from the header (`FSR_RCAS_LIMIT`).
const RCAS_LIMIT: f32 = 0.25 - 1.0 / 16.0;

fn rcp(x: f32) -> f32 {
    if x.abs() <= 1.0e-6 { 0.0 } else { 1.0 / x }
}

fn sat(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

fn luma2(c: [f32; 3]) -> f32 {
    c[2] * 0.5 + (c[0] * 0.5 + c[1])
}

fn max3(a: f32, b: f32, c: f32) -> f32 {
    a.max(b).max(c)
}

fn min3(a: f32, b: f32, c: f32) -> f32 {
    a.min(b).min(c)
}

/// Sharpen one pixel. `sharpness` in [0, 1]; the header applies `exp2(-stops)`,
/// here we expose the linear peak scale directly (1.0 = maximum RCAS lobe).
fn rcas_pixel(
    e: [f32; 3],
    b: [f32; 3],
    d: [f32; 3],
    f: [f32; 3],
    h: [f32; 3],
    sharpness: f32,
) -> [f32; 3] {
    let bl = luma2(b);
    let dl = luma2(d);
    let el = luma2(e);
    let fl = luma2(f);
    let hl = luma2(h);

    // Noise detection / limiter.
    let mut nz = 0.25 * bl + 0.25 * dl + 0.25 * fl + 0.25 * hl - el;
    let range = max3(max3(bl, dl, el), fl, hl) - min3(min3(bl, dl, el), fl, hl);
    nz = sat(nz.abs() * rcp(range));
    nz = -0.5 * nz + 1.0;

    let mut out = [0.0f32; 3];
    let mut lobe_channels = [0.0f32; 3];
    for ch in 0..3 {
        let mn4 = min3(b[ch], d[ch], f[ch]).min(h[ch]);
        let mx4 = max3(b[ch], d[ch], f[ch]).max(h[ch]);
        let hit_min = mn4.min(e[ch]) * rcp(4.0 * mx4);
        let hit_max = (1.0 - mx4.max(e[ch])) * rcp(4.0 * mn4 - 4.0);
        lobe_channels[ch] = (-hit_min).max(hit_max);
    }
    let mut lobe = (-RCAS_LIMIT)
        .max(max3(lobe_channels[0], lobe_channels[1], lobe_channels[2]).min(0.0))
        * sharpness;
    lobe *= nz;
    let rcp_l = rcp(4.0 * lobe + 1.0);
    for ch in 0..3 {
        out[ch] = (lobe * b[ch] + lobe * d[ch] + lobe * h[ch] + lobe * f[ch] + e[ch]) * rcp_l;
    }
    out
}

/// Sharpen a whole image in place-of a new buffer. `sharpness` clamped to
/// [0, 1]; 0 returns the input unchanged.
pub fn rcas_sharpen(src: &FsrImage, sharpness: f32) -> FsrImage {
    let s = sharpness.clamp(0.0, 1.0);
    let w = src.width();
    let h = src.height();
    let mut pixels = vec![[0.0f32; 3]; w as usize * h as usize];
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let e = src.load(x, y);
            let out = if s <= 0.0 {
                e
            } else {
                rcas_pixel(
                    e,
                    src.load(x, y - 1),
                    src.load(x - 1, y),
                    src.load(x + 1, y),
                    src.load(x, y + 1),
                    s,
                )
            };
            let idx = y as usize * w as usize + x as usize;
            // RCAS can produce tiny negatives on extreme lobes; clamp to the
            // non-negative linear-HDR domain the buffer requires.
            pixels[idx] = [out[0].max(0.0), out[1].max(0.0), out[2].max(0.0)];
        }
    }
    FsrImage::new(w, h, pixels).expect("rcas output is well-formed")
}
