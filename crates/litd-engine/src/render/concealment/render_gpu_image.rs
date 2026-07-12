//! Readback image + per-region pixel metrics for the concealment GPU FSV.
//!
//! The GPU render path (#1627) draws one concealment effect per horizontal
//! stripe into an offscreen RGBA8 target, copies it back, and measures each
//! stripe here. These metrics are the pixel-level source of truth the FSV
//! example and the GPU test assert against (#800).

use std::{fs, path::Path};

use serde::{Deserialize, Serialize};

use crate::EngineError;

/// Pixel statistics over one rectangular region of the readback image.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConcealmentRegionMetrics {
    pub avg_r: f32,
    pub avg_g: f32,
    pub avg_b: f32,
    pub avg_luma: f32,
    pub max_luma: f32,
    pub nonblack_ratio: f32,
    pub alpha_opaque_ratio: f32,
    pub region: [u32; 4],
    /// FNV-1a of the region's raw RGBA bytes: distinctness fingerprint.
    pub checksum: String,
}

/// A CPU copy of the concealment gallery render target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConcealmentGpuImage {
    pub width: u32,
    pub height: u32,
    pixels: Vec<[u8; 4]>,
}

impl ConcealmentGpuImage {
    pub(super) fn from_pixels(width: u32, height: u32, pixels: Vec<[u8; 4]>) -> Self {
        Self {
            width,
            height,
            pixels,
        }
    }

    pub fn pixels(&self) -> &[[u8; 4]] {
        &self.pixels
    }

    pub fn checksum(&self) -> String {
        litd_hash::fnv1a64_hex(&self.bmp_bytes())
    }

    /// Measure a clamped `[x, y, w, h]` region.
    pub fn measure_region(&self, region: [u32; 4]) -> ConcealmentRegionMetrics {
        let [x0, y0, rw, rh] = region;
        let x_end = (x0 + rw).min(self.width);
        let y_end = (y0 + rh).min(self.height);
        let mut sum_r = 0.0f32;
        let mut sum_g = 0.0f32;
        let mut sum_b = 0.0f32;
        let mut sum_luma = 0.0f32;
        let mut max_luma = 0.0f32;
        let mut nonblack = 0u32;
        let mut opaque = 0u32;
        let mut raw = Vec::with_capacity(((x_end - x0) * (y_end - y0) * 4) as usize);
        for y in y0..y_end {
            for x in x0..x_end {
                let [r, g, b, a] = self.pixels[(y * self.width + x) as usize];
                raw.extend_from_slice(&[r, g, b, a]);
                let (rf, gf, bf) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
                let l = 0.2126 * rf + 0.7152 * gf + 0.0722 * bf;
                sum_r += rf;
                sum_g += gf;
                sum_b += bf;
                sum_luma += l;
                max_luma = max_luma.max(l);
                if r > 8 || g > 8 || b > 8 {
                    nonblack += 1;
                }
                if a == 255 {
                    opaque += 1;
                }
            }
        }
        let total = ((x_end - x0) * (y_end - y0)).max(1) as f32;
        ConcealmentRegionMetrics {
            avg_r: sum_r / total,
            avg_g: sum_g / total,
            avg_b: sum_b / total,
            avg_luma: sum_luma / total,
            max_luma,
            nonblack_ratio: nonblack as f32 / total,
            alpha_opaque_ratio: opaque as f32 / total,
            region,
            checksum: litd_hash::fnv1a64_hex(&raw),
        }
    }

    pub fn write_bmp(&self, path: impl AsRef<Path>) -> Result<(), EngineError> {
        fs::write(path.as_ref(), self.bmp_bytes()).map_err(|error| {
            EngineError::ConcealmentVfxInvalidConfig {
                state: "gpu".to_string(),
                field: "render_gpu.image.write".to_string(),
                reason: format!("failed to write {}: {error}", path.as_ref().display()),
            }
        })
    }

    pub fn bmp_bytes(&self) -> Vec<u8> {
        let row_stride = (self.width as usize * 3).div_ceil(4) * 4;
        let pixel_bytes = row_stride * self.height as usize;
        let file_size = 54 + pixel_bytes;
        let mut bytes = Vec::with_capacity(file_size);
        bytes.extend_from_slice(b"BM");
        bytes.extend_from_slice(&(file_size as u32).to_le_bytes());
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        bytes.extend_from_slice(&(54_u32).to_le_bytes());
        bytes.extend_from_slice(&(40_u32).to_le_bytes());
        bytes.extend_from_slice(&(self.width as i32).to_le_bytes());
        bytes.extend_from_slice(&(self.height as i32).to_le_bytes());
        bytes.extend_from_slice(&(1_u16).to_le_bytes());
        bytes.extend_from_slice(&(24_u16).to_le_bytes());
        bytes.extend_from_slice(&(0_u32).to_le_bytes());
        bytes.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
        bytes.extend_from_slice(&(2835_i32).to_le_bytes());
        bytes.extend_from_slice(&(2835_i32).to_le_bytes());
        bytes.extend_from_slice(&(0_u32).to_le_bytes());
        bytes.extend_from_slice(&(0_u32).to_le_bytes());
        let padding = row_stride - self.width as usize * 3;
        for y in (0..self.height).rev() {
            for x in 0..self.width {
                let [r, g, b, _] = self.pixels[(y * self.width + x) as usize];
                bytes.extend_from_slice(&[b, g, r]);
            }
            bytes.extend(std::iter::repeat_n(0, padding));
        }
        bytes
    }
}
