//! Auto-generated minimap raster + loading-screen preview authoring (#816).
//!
//! [`generate_minimap`] derives a deterministic RGBA minimap image directly from the
//! authored terrain cells of an [`crate::history::EditorDocument`]: one coloured block per
//! tile (stable colour hashed from the tile id, shaded by height), with player start
//! locations overlaid as markers. The output is fully deterministic -- the same document
//! always yields the same pixels and the same sha256 -- so it can be regenerated on load
//! and used as both the in-game minimap and the loading-screen / map-preview image.

use std::collections::BTreeMap;

use litd_hash::sha256_hex;
use serde::{Deserialize, Serialize};

use litd_engine::EngineError;

use crate::history::EditorDocument;

const MAX_PIXELS_PER_TILE: u32 = 32;
const MAX_MINIMAP_DIMENSION: u32 = 4096;

/// Controls minimap raster resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MinimapSpec {
    pub pixels_per_tile: u32,
}

impl Default for MinimapSpec {
    fn default() -> Self {
        Self { pixels_per_tile: 4 }
    }
}

/// A generated minimap image plus the metadata proving how it was derived.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MinimapImage {
    pub width: u32,
    pub height: u32,
    pub pixels_per_tile: u32,
    pub source_cell_count: usize,
    pub start_location_count: usize,
    /// Row-major RGBA8 pixels, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
    pub sha256: String,
    /// Stable colour chosen for each distinct tile id (before height shading).
    pub tile_color_legend: BTreeMap<String, [u8; 4]>,
}

impl MinimapImage {
    /// Colour of the pixel at `(x, y)` (top-left origin).
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = ((y * self.width + x) * 4) as usize;
        Some([
            self.rgba[index],
            self.rgba[index + 1],
            self.rgba[index + 2],
            self.rgba[index + 3],
        ])
    }
}

/// Loading-screen / map-preview metadata referencing a generated minimap (#816).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadingScreenPreview {
    pub map_title: String,
    pub hint: String,
    pub minimap_sha256: String,
    pub preview_width: u32,
    pub preview_height: u32,
    pub tile_count: usize,
    pub start_location_count: usize,
    pub region_count: usize,
}

/// Generate a deterministic minimap raster from the authored terrain cells.
pub fn generate_minimap(
    document: &EditorDocument,
    spec: MinimapSpec,
) -> Result<MinimapImage, EngineError> {
    document.validate()?;
    if spec.pixels_per_tile == 0 || spec.pixels_per_tile > MAX_PIXELS_PER_TILE {
        return invalid_minimap(
            "spec.pixels_per_tile",
            format!("pixels_per_tile must be in 1..={MAX_PIXELS_PER_TILE}"),
        );
    }
    if document.terrain_cells.is_empty() {
        return invalid_minimap(
            "terrain_cells",
            "cannot generate a minimap for a document with no terrain cells",
        );
    }

    let (min_x, min_z, max_x, max_z) = tile_bounds(document);
    let tiles_wide = (max_x - min_x + 1) as u32;
    let tiles_tall = (max_z - min_z + 1) as u32;
    let width = tiles_wide * spec.pixels_per_tile;
    let height = tiles_tall * spec.pixels_per_tile;
    if width > MAX_MINIMAP_DIMENSION || height > MAX_MINIMAP_DIMENSION {
        return invalid_minimap(
            "dimensions",
            format!(
                "minimap {width}x{height} exceeds max {MAX_MINIMAP_DIMENSION} per side; lower pixels_per_tile"
            ),
        );
    }

    let (min_height, max_height) = height_bounds(document);
    let mut legend: BTreeMap<String, [u8; 4]> = BTreeMap::new();
    let mut rgba = vec![0u8; (width * height * 4) as usize];

    for cell in document.terrain_cells.values() {
        let base = *legend
            .entry(cell.tile_id.clone())
            .or_insert_with(|| stable_tile_color(&cell.tile_id));
        let shade = height_shade(cell.height, min_height, max_height);
        let color = shade_color(base, shade);
        let tile_col = (cell.tile_x - min_x) as u32;
        // Higher tile_z is further "north"; place it at the top of the image.
        let tile_row = (max_z - cell.tile_z) as u32;
        fill_tile_block(&mut rgba, width, tile_col, tile_row, spec.pixels_per_tile, color);
    }

    let start_location_count =
        overlay_start_locations(document, &mut rgba, width, height, spec, min_x, max_z);

    let sha256 = sha256_hex(&rgba);
    Ok(MinimapImage {
        width,
        height,
        pixels_per_tile: spec.pixels_per_tile,
        source_cell_count: document.terrain_cells.len(),
        start_location_count,
        rgba,
        sha256,
        tile_color_legend: legend,
    })
}

/// Build a loading-screen preview referencing a freshly generated minimap.
pub fn build_loading_screen(
    document: &EditorDocument,
    minimap: &MinimapImage,
    map_title: impl Into<String>,
    hint: impl Into<String>,
) -> Result<LoadingScreenPreview, EngineError> {
    let map_title = map_title.into();
    let hint = hint.into();
    if map_title.trim().is_empty() {
        return invalid_minimap("loading_screen.map_title", "map_title must be non-empty");
    }
    if map_title.contains(['\n', '\r']) || hint.contains(['\n', '\r']) {
        return invalid_minimap(
            "loading_screen.text",
            "map_title and hint must be single-line",
        );
    }
    Ok(LoadingScreenPreview {
        map_title,
        hint,
        minimap_sha256: minimap.sha256.clone(),
        preview_width: minimap.width,
        preview_height: minimap.height,
        tile_count: minimap.source_cell_count,
        start_location_count: minimap.start_location_count,
        region_count: document.regions.len(),
    })
}

fn tile_bounds(document: &EditorDocument) -> (i32, i32, i32, i32) {
    let mut min_x = i32::MAX;
    let mut min_z = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_z = i32::MIN;
    for cell in document.terrain_cells.values() {
        min_x = min_x.min(cell.tile_x);
        min_z = min_z.min(cell.tile_z);
        max_x = max_x.max(cell.tile_x);
        max_z = max_z.max(cell.tile_z);
    }
    (min_x, min_z, max_x, max_z)
}

fn height_bounds(document: &EditorDocument) -> (f32, f32) {
    let mut min_height = f32::INFINITY;
    let mut max_height = f32::NEG_INFINITY;
    for cell in document.terrain_cells.values() {
        min_height = min_height.min(cell.height);
        max_height = max_height.max(cell.height);
    }
    (min_height, max_height)
}

fn height_shade(height: f32, min_height: f32, max_height: f32) -> f32 {
    let span = max_height - min_height;
    if span.abs() <= f32::EPSILON {
        return 1.0;
    }
    // Map lowest terrain to 0.65 brightness, highest to 1.0.
    let normalized = ((height - min_height) / span).clamp(0.0, 1.0);
    0.65 + 0.35 * normalized
}

fn stable_tile_color(tile_id: &str) -> [u8; 4] {
    // Deterministic, cross-platform: hash the tile id and read the first RGB bytes.
    let digest = sha256_hex(tile_id.as_bytes());
    let bytes = digest.as_bytes();
    let r = hex_pair(bytes[0], bytes[1]);
    let g = hex_pair(bytes[2], bytes[3]);
    let b = hex_pair(bytes[4], bytes[5]);
    // Keep colours in a mid-tone band so height shading stays legible.
    [64 + r / 2, 64 + g / 2, 64 + b / 2, 255]
}

fn hex_pair(hi: u8, lo: u8) -> u8 {
    (hex_val(hi) << 4) | hex_val(lo)
}

fn hex_val(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        b'A'..=b'F' => c - b'A' + 10,
        _ => 0,
    }
}

fn shade_color(color: [u8; 4], shade: f32) -> [u8; 4] {
    [
        (color[0] as f32 * shade).round().clamp(0.0, 255.0) as u8,
        (color[1] as f32 * shade).round().clamp(0.0, 255.0) as u8,
        (color[2] as f32 * shade).round().clamp(0.0, 255.0) as u8,
        color[3],
    ]
}

fn fill_tile_block(
    rgba: &mut [u8],
    width: u32,
    tile_col: u32,
    tile_row: u32,
    ppt: u32,
    color: [u8; 4],
) {
    for dy in 0..ppt {
        for dx in 0..ppt {
            let px = tile_col * ppt + dx;
            let py = tile_row * ppt + dy;
            let index = ((py * width + px) * 4) as usize;
            rgba[index..index + 4].copy_from_slice(&color);
        }
    }
}

fn overlay_start_locations(
    document: &EditorDocument,
    rgba: &mut [u8],
    width: u32,
    height: u32,
    spec: MinimapSpec,
    min_x: i32,
    max_z: i32,
) -> usize {
    let marker = [255u8, 232, 64, 255];
    let mut count = 0usize;
    for object in document.objects.values() {
        if object.kind != "StartLocation" {
            continue;
        }
        count += 1;
        // Object world XZ maps to tile columns/rows; one world unit == one tile.
        let world = object.transform.translation;
        let tile_x = world.x.round() as i32;
        let tile_z = world.z.round() as i32;
        let col = (tile_x - min_x).max(0) as u32;
        let row = (max_z - tile_z).max(0) as u32;
        let cx = (col * spec.pixels_per_tile + spec.pixels_per_tile / 2).min(width - 1);
        let cy = (row * spec.pixels_per_tile + spec.pixels_per_tile / 2).min(height - 1);
        stamp_marker(rgba, width, height, cx, cy, marker);
    }
    count
}

fn stamp_marker(rgba: &mut [u8], width: u32, height: u32, cx: u32, cy: u32, color: [u8; 4]) {
    for dy in -1i32..=1 {
        for dx in -1i32..=1 {
            let x = cx as i32 + dx;
            let y = cy as i32 + dy;
            if x < 0 || y < 0 || x as u32 >= width || y as u32 >= height {
                continue;
            }
            let index = ((y as u32 * width + x as u32) * 4) as usize;
            rgba[index..index + 4].copy_from_slice(&color);
        }
    }
}

fn invalid_minimap<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(EngineError::UiRenderInvalidConfig {
        field: format!("editor.world_minimap.{}", field.into()),
        reason: reason.into(),
    })
}

#[cfg(test)]
#[path = "world_minimap_tests.rs"]
mod tests;
