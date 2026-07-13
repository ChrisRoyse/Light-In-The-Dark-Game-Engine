use litd_engine::math::{Quat, Transform, Vec3};

use crate::history::{EditorDocument, EditorObject};
use crate::mcp_world_tools::sample_issue918_document;

use super::*;

fn sample_document() -> EditorDocument {
    sample_issue918_document()
}

#[test]
fn generates_expected_dimensions() {
    let document = sample_document();
    let minimap = generate_minimap(&document, MinimapSpec { pixels_per_tile: 4 })
        .expect("generate minimap");
    // Sample world is 4x4 tiles at 4 px/tile.
    assert_eq!(minimap.width, 16);
    assert_eq!(minimap.height, 16);
    assert_eq!(minimap.rgba.len(), (16 * 16 * 4) as usize);
    assert_eq!(minimap.source_cell_count, 16);
    assert_eq!(minimap.sha256.len(), 64);
    assert!(!minimap.tile_color_legend.is_empty());
}

#[test]
fn generation_is_deterministic() {
    let document = sample_document();
    let a = generate_minimap(&document, MinimapSpec::default()).unwrap();
    let b = generate_minimap(&document, MinimapSpec::default()).unwrap();
    assert_eq!(a.sha256, b.sha256);
    assert_eq!(a.rgba, b.rgba);
}

#[test]
fn pixel_reflects_tile_legend_color() {
    let document = sample_document();
    let minimap = generate_minimap(&document, MinimapSpec { pixels_per_tile: 4 }).unwrap();
    // Every non-transparent pixel must be derivable from the legend after shading; assert
    // the top-left tile block is uniformly filled (a single tile's shaded colour).
    let corner = minimap.pixel(0, 0).expect("corner pixel");
    for dx in 0..4 {
        for dy in 0..4 {
            assert_eq!(minimap.pixel(dx, dy).unwrap(), corner);
        }
    }
    assert_eq!(corner[3], 255, "tiles are opaque");
}

#[test]
fn changing_a_tile_changes_the_hash() {
    let document = sample_document();
    let base = generate_minimap(&document, MinimapSpec::default()).unwrap();

    let mut edited = document.clone();
    let first_key = edited.terrain_cells.keys().next().unwrap().clone();
    edited
        .terrain_cells
        .get_mut(&first_key)
        .unwrap()
        .tile_id = "tile.lava.molten".to_string();
    let changed = generate_minimap(&edited, MinimapSpec::default()).unwrap();
    assert_ne!(base.sha256, changed.sha256);
}

#[test]
fn start_location_marker_is_overlaid() {
    let mut document = sample_document();
    document
        .upsert_object(
            EditorObject::new(
                "start_p1",
                "StartLocation",
                None,
                Transform::from_trs(Vec3::new(0.0, 0.0, 3.0), Quat::IDENTITY, Vec3::ONE),
            )
            .with_property("player_id", "player_1")
            .with_property("kind", "start_location"),
        )
        .unwrap();
    let minimap = generate_minimap(&document, MinimapSpec { pixels_per_tile: 4 }).unwrap();
    assert_eq!(minimap.start_location_count, 1);
    // The marker colour must appear somewhere in the raster.
    let marker = [255u8, 232, 64, 255];
    let found = minimap
        .rgba
        .chunks_exact(4)
        .any(|px| px == marker);
    assert!(found, "start-location marker colour not found in raster");
}

#[test]
fn empty_terrain_errors_loudly() {
    let document = EditorDocument::new("calyx://world/empty", "empty-rev-1").unwrap();
    assert!(document.terrain_cells.is_empty());
    let result = generate_minimap(&document, MinimapSpec::default());
    assert!(result.is_err(), "empty terrain must error, not silently produce empty");
}

#[test]
fn rejects_invalid_pixels_per_tile() {
    let document = sample_document();
    assert!(generate_minimap(&document, MinimapSpec { pixels_per_tile: 0 }).is_err());
    assert!(generate_minimap(&document, MinimapSpec { pixels_per_tile: 999 }).is_err());
}

#[test]
fn loading_screen_references_minimap() {
    let document = sample_document();
    let minimap = generate_minimap(&document, MinimapSpec::default()).unwrap();
    let preview = build_loading_screen(&document, &minimap, "Issue 918 World", "Hold the line.")
        .expect("loading screen");
    assert_eq!(preview.minimap_sha256, minimap.sha256);
    assert_eq!(preview.preview_width, minimap.width);
    assert_eq!(preview.tile_count, 16);
    assert!(build_loading_screen(&document, &minimap, "  ", "hint").is_err());
}
