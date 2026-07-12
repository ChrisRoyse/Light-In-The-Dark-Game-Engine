//! Linear-HDR image buffer plus the readback-comparison metrics (PSNR / SSIM /
//! checksum) used to prove FSR upscale quality against a native reference.
//!
//! Pixels are stored as linear RGB (`[f32; 3]`) exactly as FSR consumes them:
//! the upscaler runs in linear HDR ahead of tonemap, per the FSR integration
//! guidance (GPUOpen FSR SDK, "Placement in the frame").

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::EngineError;

/// A linear-HDR RGB image. Row-major, `width * height` pixels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FsrImage {
    width: u32,
    height: u32,
    pixels: Vec<[f32; 3]>,
}

impl FsrImage {
    /// Build from raw linear pixels, validating the length and finiteness.
    pub fn new(width: u32, height: u32, pixels: Vec<[f32; 3]>) -> Result<Self, EngineError> {
        if width == 0 || height == 0 {
            return invalid("image.dims", "width and height must be non-zero");
        }
        let expected = width as usize * height as usize;
        if pixels.len() != expected {
            return invalid(
                "image.pixels",
                format!("expected {expected} pixels, got {}", pixels.len()),
            );
        }
        if pixels
            .iter()
            .flatten()
            .any(|component| !component.is_finite() || *component < 0.0)
        {
            return invalid(
                "image.pixels",
                "linear-HDR components must be finite and non-negative",
            );
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Solid-color image of the given size (test / clear helper).
    pub fn solid(width: u32, height: u32, color: [f32; 3]) -> Result<Self, EngineError> {
        Self::new(width, height, vec![color; width as usize * height as usize])
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn pixels(&self) -> &[[f32; 3]] {
        &self.pixels
    }

    /// Clamp integer coordinates into range and fetch the pixel.
    pub fn load(&self, x: i32, y: i32) -> [f32; 3] {
        let cx = x.clamp(0, self.width as i32 - 1) as usize;
        let cy = y.clamp(0, self.height as i32 - 1) as usize;
        self.pixels[cy * self.width as usize + cx]
    }

    /// Bilinear sample at continuous pixel-center coordinates (texel space,
    /// where integer `p` addresses the centre of texel `p`).
    pub fn sample_bilinear(&self, px: f32, py: f32) -> [f32; 3] {
        let fx = px.floor();
        let fy = py.floor();
        let tx = px - fx;
        let ty = py - fy;
        let x0 = fx as i32;
        let y0 = fy as i32;
        let c00 = self.load(x0, y0);
        let c10 = self.load(x0 + 1, y0);
        let c01 = self.load(x0, y0 + 1);
        let c11 = self.load(x0 + 1, y0 + 1);
        let mut out = [0.0f32; 3];
        for ch in 0..3 {
            let top = c00[ch] * (1.0 - tx) + c10[ch] * tx;
            let bot = c01[ch] * (1.0 - tx) + c11[ch] * tx;
            out[ch] = top * (1.0 - ty) + bot * ty;
        }
        out
    }

    /// Box-filter downsample to a lower resolution (produces the internal
    /// render target that FSR reconstructs back to display resolution).
    pub fn downsample(&self, width: u32, height: u32) -> Result<Self, EngineError> {
        if width == 0 || height == 0 || width > self.width || height > self.height {
            return invalid(
                "image.downsample",
                "target must be non-zero and no larger than the source",
            );
        }
        let sx = self.width as f32 / width as f32;
        let sy = self.height as f32 / height as f32;
        let mut pixels = vec![[0.0f32; 3]; width as usize * height as usize];
        for oy in 0..height {
            for ox in 0..width {
                let x0 = (ox as f32 * sx).floor() as i32;
                let x1 = (((ox + 1) as f32 * sx).ceil() as i32).max(x0 + 1);
                let y0 = (oy as f32 * sy).floor() as i32;
                let y1 = (((oy + 1) as f32 * sy).ceil() as i32).max(y0 + 1);
                let mut acc = [0.0f32; 3];
                let mut count = 0.0f32;
                for y in y0..y1 {
                    for x in x0..x1 {
                        let c = self.load(x, y);
                        for ch in 0..3 {
                            acc[ch] += c[ch];
                        }
                        count += 1.0;
                    }
                }
                let inv = 1.0 / count.max(1.0);
                pixels[oy as usize * width as usize + ox as usize] =
                    [acc[0] * inv, acc[1] * inv, acc[2] * inv];
            }
        }
        Self::new(width, height, pixels)
    }

    /// Deterministic content hash for state readback assertions.
    pub fn checksum(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.width.to_le_bytes());
        hasher.update(self.height.to_le_bytes());
        for pixel in &self.pixels {
            for component in pixel {
                hasher.update(component.to_le_bytes());
            }
        }
        format!("{:x}", hasher.finalize())
    }
}

fn luma(color: [f32; 3]) -> f32 {
    0.2126 * color[0] + 0.7152 * color[1] + 0.0722 * color[2]
}

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// Peak-signal-to-noise ratio (dB) between two same-sized images, computed on
/// tonemap-clamped SDR values so the floor is comparable to a displayed frame.
pub fn psnr(reference: &FsrImage, candidate: &FsrImage) -> Result<f64, EngineError> {
    require_same_dims(reference, candidate)?;
    let mut sse = 0.0f64;
    let n = reference.pixels.len() as f64 * 3.0;
    for (r, c) in reference.pixels.iter().zip(candidate.pixels.iter()) {
        for ch in 0..3 {
            let d = clamp01(r[ch]) as f64 - clamp01(c[ch]) as f64;
            sse += d * d;
        }
    }
    let mse = sse / n;
    if mse <= f64::EPSILON {
        return Ok(f64::INFINITY);
    }
    Ok(10.0 * (1.0 / mse).log10())
}

/// Mean structural similarity over 8x8 luminance blocks (Wang et al. 2004),
/// C1 = (0.01)^2, C2 = (0.03)^2 on the [0, 1] SDR luminance range.
pub fn ssim(reference: &FsrImage, candidate: &FsrImage) -> Result<f64, EngineError> {
    require_same_dims(reference, candidate)?;
    const C1: f64 = 0.01 * 0.01;
    const C2: f64 = 0.03 * 0.03;
    const BLOCK: u32 = 8;
    let w = reference.width;
    let h = reference.height;
    let mut total = 0.0f64;
    let mut blocks = 0.0f64;
    let mut by = 0;
    while by < h {
        let mut bx = 0;
        while bx < w {
            let (mut mr, mut mc) = (0.0f64, 0.0f64);
            let (mut vr, mut vc, mut cov) = (0.0f64, 0.0f64, 0.0f64);
            let mut n = 0.0f64;
            let mut rs = Vec::new();
            let mut cs = Vec::new();
            for y in by..(by + BLOCK).min(h) {
                for x in bx..(bx + BLOCK).min(w) {
                    let idx = y as usize * w as usize + x as usize;
                    let rl = clamp01(luma(reference.pixels[idx])) as f64;
                    let cl = clamp01(luma(candidate.pixels[idx])) as f64;
                    mr += rl;
                    mc += cl;
                    rs.push(rl);
                    cs.push(cl);
                    n += 1.0;
                }
            }
            mr /= n;
            mc /= n;
            for i in 0..rs.len() {
                vr += (rs[i] - mr) * (rs[i] - mr);
                vc += (cs[i] - mc) * (cs[i] - mc);
                cov += (rs[i] - mr) * (cs[i] - mc);
            }
            let denom = n.max(1.0);
            vr /= denom;
            vc /= denom;
            cov /= denom;
            let numerator = (2.0 * mr * mc + C1) * (2.0 * cov + C2);
            let denominator = (mr * mr + mc * mc + C1) * (vr + vc + C2);
            total += numerator / denominator;
            blocks += 1.0;
            bx += BLOCK;
        }
        by += BLOCK;
    }
    Ok(total / blocks.max(1.0))
}

fn require_same_dims(a: &FsrImage, b: &FsrImage) -> Result<(), EngineError> {
    if a.width != b.width || a.height != b.height {
        return invalid(
            "image.compare",
            format!(
                "dimensions differ: {}x{} vs {}x{}",
                a.width, a.height, b.width, b.height
            ),
        );
    }
    Ok(())
}

fn invalid<T>(field: impl Into<String>, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(EngineError::FsrUpscaleInvalidConfig {
        field: field.into(),
        reason: reason.into(),
    })
}
