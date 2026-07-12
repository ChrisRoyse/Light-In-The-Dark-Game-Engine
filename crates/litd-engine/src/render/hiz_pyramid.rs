//! Hierarchical-Z (Hi-Z) depth pyramid for two-phase GPU-driven occlusion culling
//! (issue #1740).
//!
//! The pyramid is a **max-reduction** mip chain over a min-depth buffer: mip 0 is the
//! rasterized nearest-surface depth (smaller depth == nearer; `1.0` == cleared/far),
//! and each higher mip texel stores the MAXIMUM of its four children. Sampling the
//! coarse region max lets an occlusion test conclude "this candidate is behind every
//! surface already drawn across its whole screen footprint" in near-`O(1)`.
//!
//! Design follows the canonical GPU-driven two-phase pipeline: Aaltonen & Haar,
//! "GPU-Driven Rendering Pipelines" (SIGGRAPH 2015, Ubisoft); the vkguide.dev compute
//! culling chapter; and RasterGrid's "Hierarchical-Z map based occlusion culling"
//! (2010) -- all specify a max-of-nearest depth pyramid sampled at the mip level whose
//! texels cover the candidate's bounding rect.
//!
//! ## Conservative-correctness (no false occlusion)
//!
//! `max_over_rect` samples every mip-`L` texel that overlaps the candidate's base-mip
//! footprint, where `L` is chosen so that span is `<= 1` texel per axis. Each mip-`L`
//! texel stores the max nearest-depth over a *superset* of the base texels it covers,
//! so the sampled value is `>=` the true max nearest-depth over the candidate's exact
//! footprint. Therefore `candidate_depth > sampled_max` implies the candidate is behind
//! a nearer surface at *every* pixel it covers -- it contributes zero visible pixels,
//! so culling it cannot change the final image. This is proven end-to-end by the FSV
//! image-hash equality against the brute-force reference (`issue1740_*_fsv`).

use crate::render::batching::ScreenRect;

/// Cleared/far depth: nothing rendered. Max-reduction of an all-far region stays far,
/// so nothing is ever culled against empty regions (correct first-frame behavior).
pub const FAR_DEPTH: f32 = 1.0;

/// A min-depth (nearest-surface) buffer in normalized device depth `[0, 1]`, row-major.
#[derive(Debug, Clone, PartialEq)]
pub struct DepthBuffer {
    width: u32,
    height: u32,
    depth: Vec<f32>,
}

impl DepthBuffer {
    /// A `width x height` buffer cleared to [`FAR_DEPTH`].
    pub fn new_far(width: u32, height: u32) -> Self {
        let len = (width as usize) * (height as usize);
        Self {
            width,
            height,
            depth: vec![FAR_DEPTH; len],
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// The nearest-surface depth at `(x, y)`.
    pub fn at(&self, x: u32, y: u32) -> f32 {
        self.depth[(y as usize) * (self.width as usize) + (x as usize)]
    }

    /// Rasterizes a flat quad covering `rect` at constant `depth`, keeping the nearest
    /// (min) value per texel -- the standard opaque depth test. Coverage uses the same
    /// [`rect_to_texels`] mapping as the occlusion query, so the depth buffer and the
    /// Hi-Z test agree texel-for-texel.
    pub fn raster_rect(&mut self, rect: ScreenRect, depth: f32) {
        let Some((x0, y0, x1, y1)) = rect_to_texels(rect, self.width, self.height) else {
            return;
        };
        for y in y0..=y1 {
            let row = (y as usize) * (self.width as usize);
            for x in x0..=x1 {
                let slot = &mut self.depth[row + x as usize];
                if depth < *slot {
                    *slot = depth;
                }
            }
        }
    }
}

/// A max-reduction Hi-Z mip chain built from a [`DepthBuffer`].
#[derive(Debug, Clone)]
pub struct HiZPyramid {
    /// `levels[0]` is mip 0 (full res); each higher level halves each dimension
    /// (rounding up). Stored row-major; `dims[l]` is `(width, height)` of level `l`.
    levels: Vec<Vec<f32>>,
    dims: Vec<(u32, u32)>,
}

impl HiZPyramid {
    /// Builds the max-reduction pyramid from `buffer`. Mip 0 is a copy of the depth
    /// buffer; each subsequent mip texel is the max of its (up to four) children.
    pub fn build(buffer: &DepthBuffer) -> Self {
        let mut levels = vec![buffer.depth.clone()];
        let mut dims = vec![(buffer.width, buffer.height)];

        let (mut w, mut h) = (buffer.width, buffer.height);
        while w > 1 || h > 1 {
            let nw = w.div_ceil(2).max(1);
            let nh = h.div_ceil(2).max(1);
            let prev = levels.last().expect("at least mip 0 present");
            let mut next = vec![f32::NEG_INFINITY; (nw as usize) * (nh as usize)];
            for ny in 0..nh {
                for nx in 0..nw {
                    let mut m = f32::NEG_INFINITY;
                    // Fold the up-to-2x2 child block, clamping the odd right/bottom edge
                    // so a wider parent never reads out of bounds.
                    for dy in 0..2 {
                        let sy = (ny * 2 + dy).min(h - 1);
                        for dx in 0..2 {
                            let sx = (nx * 2 + dx).min(w - 1);
                            let v = prev[(sy as usize) * (w as usize) + sx as usize];
                            if v > m {
                                m = v;
                            }
                        }
                    }
                    next[(ny as usize) * (nw as usize) + nx as usize] = m;
                }
            }
            levels.push(next);
            dims.push((nw, nh));
            w = nw;
            h = nh;
        }

        Self { levels, dims }
    }

    /// Number of mip levels (>= 1).
    pub fn level_count(&self) -> usize {
        self.levels.len()
    }

    /// `(width, height)` of mip `level`.
    pub fn level_dims(&self, level: usize) -> (u32, u32) {
        self.dims[level]
    }

    /// The stored max-depth texel at `(x, y)` in mip `level`.
    pub fn texel(&self, level: usize, x: u32, y: u32) -> f32 {
        let (w, _) = self.dims[level];
        self.levels[level][(y as usize) * (w as usize) + x as usize]
    }

    /// The conservative maximum nearest-surface depth over `rect`'s screen footprint.
    ///
    /// Selects the coarsest-necessary mip `L` whose texels span `<= 1` per axis over the
    /// footprint, then returns the max of the overlapped mip-`L` texels. Guaranteed
    /// `>=` the true max over the exact base footprint (see module docs). Returns
    /// [`FAR_DEPTH`] when the rect maps outside the buffer.
    pub fn max_over_rect(&self, rect: ScreenRect) -> f32 {
        let (base_w, base_h) = self.dims[0];
        let Some((x0, y0, x1, y1)) = rect_to_texels(rect, base_w, base_h) else {
            return FAR_DEPTH;
        };

        // Pick the level where the footprint spans at most 2 texels on each axis.
        let mut level = 0usize;
        while level + 1 < self.levels.len() {
            let sx = (x1 >> level) - (x0 >> level);
            let sy = (y1 >> level) - (y0 >> level);
            if sx <= 1 && sy <= 1 {
                break;
            }
            level += 1;
        }

        let (lw, lh) = self.dims[level];
        let lx0 = (x0 >> level).min(lw - 1);
        let lx1 = (x1 >> level).min(lw - 1);
        let ly0 = (y0 >> level).min(lh - 1);
        let ly1 = (y1 >> level).min(lh - 1);

        let mut m = f32::NEG_INFINITY;
        for ly in ly0..=ly1 {
            for lx in lx0..=lx1 {
                let v = self.texel(level, lx, ly);
                if v > m {
                    m = v;
                }
            }
        }
        m
    }
}

/// Maps a normalized `[0, 1]^2` screen rect to the inclusive integer texel range it
/// covers in a `width x height` grid, or `None` if the rect maps outside the grid.
///
/// A texel `(x, y)` is covered when its center `((x + 0.5) / width, (y + 0.5) / height)`
/// lies inside `rect`. This center-sampling rule is the single source of truth shared by
/// [`DepthBuffer::raster_rect`], [`HiZPyramid::max_over_rect`], and the color rasterizer,
/// so the depth buffer, the occlusion test, and the final image agree exactly.
pub fn rect_to_texels(rect: ScreenRect, width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
    if width == 0 || height == 0 {
        return None;
    }
    let (x0, x1) = axis_texels(rect.min.x, rect.max.x, width)?;
    let (y0, y1) = axis_texels(rect.min.y, rect.max.y, height)?;
    Some((x0, y0, x1, y1))
}

/// Inclusive texel range on one axis whose centers lie inside `[lo, hi]`. Center of
/// texel `i` is `(i + 0.5) / n`, so `lo <= center <= hi` iff
/// `lo * n - 0.5 <= i <= hi * n - 0.5`. Returns `None` when no center is covered or the
/// span falls entirely outside `[0, n)` -- no clamp-induced false coverage.
fn axis_texels(lo: f32, hi: f32, n: u32) -> Option<(u32, u32)> {
    let lo_raw = (lo * n as f32 - 0.5).ceil();
    let hi_raw = (hi * n as f32 - 0.5).floor();
    if hi_raw < lo_raw || hi_raw < 0.0 || lo_raw > (n - 1) as f32 {
        return None;
    }
    let i0 = lo_raw.max(0.0) as u32;
    let i1 = hi_raw.min((n - 1) as f32) as u32;
    Some((i0, i1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Vec2;

    fn rect(a: f32, b: f32, c: f32, d: f32) -> ScreenRect {
        ScreenRect::new(Vec2::new(a, b), Vec2::new(c, d)).unwrap()
    }

    #[test]
    fn max_over_full_rect_is_conservative() {
        // A near surface (0.2) over the left half; far (1.0) elsewhere.
        let mut buf = DepthBuffer::new_far(8, 8);
        buf.raster_rect(rect(0.0, 0.0, 0.5, 1.0), 0.2);
        let pyr = HiZPyramid::build(&buf);
        // A rect spanning both halves must report the FAR max (1.0), never the near 0.2,
        // so a farther candidate over it is NOT wrongly culled.
        assert_eq!(pyr.max_over_rect(rect(0.0, 0.0, 1.0, 1.0)), 1.0);
        // A rect fully inside the near half reports the near depth.
        assert_eq!(pyr.max_over_rect(rect(0.05, 0.05, 0.45, 0.95)), 0.2);
    }

    #[test]
    fn empty_buffer_stays_far() {
        let buf = DepthBuffer::new_far(16, 16);
        let pyr = HiZPyramid::build(&buf);
        assert_eq!(pyr.max_over_rect(rect(0.1, 0.1, 0.9, 0.9)), FAR_DEPTH);
    }

    #[test]
    fn axis_texels_center_sampling() {
        // 4 texels: centers at 0.125, 0.375, 0.625, 0.875.
        assert_eq!(axis_texels(0.0, 1.0, 4), Some((0, 3)));
        // A rect covering only the second center.
        assert_eq!(axis_texels(0.3, 0.4, 4), Some((1, 1)));
        // A sub-texel rect between centers covers nothing.
        assert_eq!(axis_texels(0.13, 0.24, 4), None);
    }
}
