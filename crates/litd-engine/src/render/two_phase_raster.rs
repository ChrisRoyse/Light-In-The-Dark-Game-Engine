//! Deterministic depth-tested color rasterizer used to prove two-phase occlusion
//! culling is image-preserving (issue #1740 FSV).
//!
//! The final visible set (two-phase) and the brute-force all-visible set are each
//! rasterized here into an RGBA8 target and hashed. Because occlusion only removes
//! instances that are behind a nearer surface across their *entire* footprint (see
//! `hiz_pyramid`), those instances never win a pixel; removing them leaves the image
//! bit-identical. The FSV asserts the two hashes match.
//!
//! Painting order and the tie rule are fixed (ascending instance id, strict
//! "nearer replaces") so the hash is a pure function of the visible *set*, independent
//! of the order the culler happened to emit ids in.

use litd_hash::sha256_hex;

use crate::render::{
    batching::RenderInstance,
    hiz_pyramid::{FAR_DEPTH, rect_to_texels},
};

/// A fixed-size RGBA8 color+depth target.
pub struct ColorTarget {
    width: u32,
    height: u32,
    color: Vec<[u8; 4]>,
    depth: Vec<f32>,
}

impl ColorTarget {
    /// A target cleared to opaque black at [`FAR_DEPTH`].
    pub fn new(width: u32, height: u32) -> Self {
        let len = (width as usize) * (height as usize);
        Self {
            width,
            height,
            color: vec![[0, 0, 0, 255]; len],
            depth: vec![FAR_DEPTH; len],
        }
    }

    /// Rasterizes `visible` (a subset of `instances`, referenced by id) with a depth
    /// test. Instances are painted in ascending-id order; a texel is overwritten only by
    /// a strictly nearer fragment, so the result depends only on which ids are visible.
    pub fn rasterize(&mut self, instances: &[RenderInstance], visible: &[u64]) {
        let mut ids: Vec<u64> = visible.to_vec();
        ids.sort_unstable();
        ids.dedup();
        for id in ids {
            let Some(inst) = instances.iter().find(|i| i.id == id) else {
                continue;
            };
            self.paint(inst);
        }
    }

    fn paint(&mut self, inst: &RenderInstance) {
        let Some((x0, y0, x1, y1)) = rect_to_texels(inst.screen_rect, self.width, self.height)
        else {
            return;
        };
        let rgba = instance_color(inst);
        let d = inst.nearest_depth;
        for y in y0..=y1 {
            let row = (y as usize) * (self.width as usize);
            for x in x0..=x1 {
                let slot = row + x as usize;
                if d < self.depth[slot] {
                    self.depth[slot] = d;
                    self.color[slot] = rgba;
                }
            }
        }
    }

    /// A stable SHA-256 over the RGBA bytes plus the target dimensions.
    pub fn image_hash(&self) -> String {
        let mut bytes = Vec::with_capacity(self.color.len() * 4 + 8);
        bytes.extend_from_slice(&self.width.to_le_bytes());
        bytes.extend_from_slice(&self.height.to_le_bytes());
        for px in &self.color {
            bytes.extend_from_slice(px);
        }
        sha256_hex(&bytes)
    }

    /// Count of non-cleared (painted) texels -- a coarse sanity signal for the FSV.
    pub fn painted_texels(&self) -> usize {
        self.depth.iter().filter(|&&d| d < FAR_DEPTH).count()
    }
}

/// A deterministic opaque color derived from the instance's mesh/material identity, so
/// two distinct meshes never alias and the image hash is meaningful. Uses the same
/// FNV-1a mixing as the rest of the engine for reproducibility.
fn instance_color(inst: &RenderInstance) -> [u8; 4] {
    let mut hasher = litd_hash::Fnv1a64::new();
    hasher.update(inst.mesh_id.as_bytes());
    hasher.update_u8(0);
    hasher.update(inst.material_id.as_bytes());
    let h = hasher.finish();
    let r = (h & 0xff) as u8;
    let g = ((h >> 8) & 0xff) as u8;
    let b = ((h >> 16) & 0xff) as u8;
    // Bias away from pure black (the clear color) so painted texels are always distinct.
    [r | 0x20, g | 0x20, b | 0x20, 255]
}
