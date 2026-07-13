//! FSV harness for terrain-editor batch B environment work:
//!   #814 lighting + day/night cycle authoring,
//!   #815 weather effects + global fog / visibility distance,
//!   #816 minimap generation + loading-screen preview.
//!
//! Source of truth: the authored environment is written through the REAL MCP world tool
//! (`place_actor_region_camera`) into the Calyx Aster world-document store, then read back
//! independently via `read_mcp_world_document` and asserted field-by-field. The minimap is
//! derived from the persisted document, written to a file, and re-read to prove the raster
//! and its sha256 survive a real store round-trip. Every acceptance boolean is `assert!`ed
//! so a failed verdict fails the process (doctrine #800 sec 2).

use std::fs;

use litd_editor::mcp_world_tools::{
    PLACE_ACTOR_REGION_CAMERA_TOOL, call_mcp_world_tool, read_mcp_world_document,
    sample_issue918_document,
};
use litd_editor::world_environment::{
    LightingKeyframe, WeatherKind, WorldEnvironment, WorldFog, WorldLighting, WorldWeather,
};
use litd_editor::world_minimap::{MinimapSpec, build_loading_screen, generate_minimap};
use serde_json::{Value, json};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_editor::fsv_support::ensure_project_root_env();
    litd_engine::init_logging();
    let (fsv_run, root) = litd_editor::fsv_support::artifact_dir_from_env(
        "LITD_ENVIRONMENT_MINIMAP_FSV_ROOT",
        "issue814_environment_minimap",
        "manual",
    )?;

    let document_path = root.join("world-document.json");
    let ledger_path = root.join("environment-ledger.json");
    let minimap_path = root.join("minimap.rgba");
    let report_path = root.join("environment-minimap-fsv-readback.json");

    // ---- #814/#815: author environment through the real MCP tool -> Aster ----------------
    let authored = authored_environment();
    let place = call_mcp_world_tool(
        PLACE_ACTOR_REGION_CAMERA_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger_path,
            "ledger_id": "issue814-environment-ledger",
            "request_id": "issue814-environment",
            "requested_by": "litd-editor-issue814-fsv",
            "initial_document": sample_issue918_document(),
            "objects": [],
            "regions": [],
            "camera": null,
            "environment": authored
        }),
    )?;
    assert_eq!(
        place.result["operation_report"]["environment_updated"], json!(true),
        "place tool must report environment_updated=true"
    );

    // Independent readback from the Aster store (not the in-memory value we sent).
    let readback = read_mcp_world_document(&document_path)?;
    let stored = &readback.document.environment;
    assert_eq!(
        *stored, authored,
        "stored environment must equal the authored environment"
    );

    // #814: the day/night curve must actually vary across the day.
    let midnight = stored.lighting.sample(0.0)?;
    let dawn = stored.lighting.sample(6.0)?;
    let noon = stored.lighting.sample(12.0)?;
    let dusk = stored.lighting.sample(18.0)?;
    assert!(
        noon.sun_intensity > dawn.sun_intensity && dawn.sun_intensity > midnight.sun_intensity,
        "day/night cycle must brighten toward noon: midnight={} dawn={} noon={}",
        midnight.sun_intensity, dawn.sun_intensity, noon.sun_intensity
    );
    assert!(stored.lighting.day_night_cycle_enabled, "cycle must be enabled");

    // #815: weather + fog persisted with concrete authored values.
    assert_eq!(stored.weather.kind, WeatherKind::Rain);
    assert!(stored.fog.enabled, "fog must be enabled");
    assert_eq!(stored.fog.visibility_distance(), 180.0);

    // ---- #816: minimap generation + loading-screen preview -------------------------------
    let minimap = generate_minimap(&readback.document, MinimapSpec { pixels_per_tile: 4 })?;
    assert_eq!(minimap.width, 16, "4x4 tiles at 4 px/tile => 16px wide");
    assert_eq!(minimap.height, 16);
    assert_eq!(minimap.rgba.len(), (16 * 16 * 4) as usize);

    // Real store round-trip: write the raster, read it back, prove sha256 stability.
    fs::write(&minimap_path, &minimap.rgba)?;
    let disk = fs::read(&minimap_path)?;
    let disk_sha = litd_hash::sha256_hex(&disk);
    assert_eq!(
        disk_sha, minimap.sha256,
        "minimap sha256 must survive the file round-trip"
    );

    // Sensitivity: editing a single tile must change the minimap sha256.
    let mut edited = readback.document.clone();
    let first_cell = edited.terrain_cells.keys().next().unwrap().clone();
    edited.terrain_cells.get_mut(&first_cell).unwrap().tile_id = "tile.lava.molten".to_string();
    let edited_minimap = generate_minimap(&edited, MinimapSpec { pixels_per_tile: 4 })?;
    assert_ne!(
        edited_minimap.sha256, minimap.sha256,
        "changing a tile must change the minimap hash"
    );

    let loading = build_loading_screen(
        &readback.document,
        &minimap,
        "Issue 918 World",
        "Hold the ashen line.",
    )?;
    assert_eq!(loading.minimap_sha256, minimap.sha256);
    assert_eq!(loading.tile_count, 16);

    // ---- edge cases (>=3, fail-closed) ---------------------------------------------------
    let edges = vec![
        edge_invalid_fog(&root)?,
        edge_empty_terrain_minimap(),
        edge_invalid_pixels_per_tile(&readback.document),
    ];

    let report = json!({
        "schema": "litd.issue814.environment_minimap_fsv.v1",
        "issues": [814, 815, 816],
        "source_of_truth": "Calyx Aster world-document environment row + file-roundtrip minimap raster",
        "happy_path": {
            "environment_updated": place.result["operation_report"]["environment_updated"],
            "document_sha256": readback.sha256,
            "stored_environment": stored,
            "day_night_samples": {
                "midnight": midnight, "dawn": dawn, "noon": noon, "dusk": dusk
            },
            "minimap": {
                "width": minimap.width,
                "height": minimap.height,
                "sha256": minimap.sha256,
                "disk_sha256": disk_sha,
                "edited_tile_sha256": edited_minimap.sha256,
                "legend_size": minimap.tile_color_legend.len()
            },
            "loading_screen": loading
        },
        "edges": edges
    });
    fs::write(&report_path, serde_json::to_vec_pretty(&report)?)?;
    let report_readback = fsv_run.record_json_file(&report_path)?;
    println!(
        "issue814_environment_minimap_fsv report={} report_sha256={} document_sha256={} minimap_sha256={} disk_sha256={} edited_sha256={}",
        report_path.display(),
        report_readback.sha256,
        readback.sha256,
        minimap.sha256,
        disk_sha,
        edited_minimap.sha256
    );
    println!("day_night midnight_sun={} noon_sun={}", midnight.sun_intensity, noon.sun_intensity);
    Ok(())
}

fn authored_environment() -> WorldEnvironment {
    WorldEnvironment {
        lighting: WorldLighting {
            time_of_day_hours: 8.0,
            day_night_cycle_enabled: true,
            cycle_duration_seconds: 300.0,
            keyframes: vec![
                LightingKeyframe {
                    hour: 0.0,
                    sun_color: [0.08, 0.10, 0.24],
                    sun_intensity: 0.04,
                    ambient_color: [0.04, 0.05, 0.14],
                    ambient_intensity: 0.08,
                },
                LightingKeyframe {
                    hour: 6.0,
                    sun_color: [0.94, 0.64, 0.40],
                    sun_intensity: 0.50,
                    ambient_color: [0.34, 0.33, 0.40],
                    ambient_intensity: 0.28,
                },
                LightingKeyframe {
                    hour: 12.0,
                    sun_color: [1.00, 0.98, 0.92],
                    sun_intensity: 1.00,
                    ambient_color: [0.55, 0.58, 0.66],
                    ambient_intensity: 0.45,
                },
                LightingKeyframe {
                    hour: 18.0,
                    sun_color: [0.97, 0.50, 0.28],
                    sun_intensity: 0.48,
                    ambient_color: [0.30, 0.27, 0.34],
                    ambient_intensity: 0.26,
                },
            ],
        },
        weather: WorldWeather {
            kind: WeatherKind::Rain,
            intensity: 0.7,
            wind_direction_degrees: 220.0,
            wind_speed: 9.0,
        },
        fog: WorldFog {
            enabled: true,
            color: [0.50, 0.54, 0.62],
            density: 0.4,
            start_distance: 15.0,
            end_distance: 180.0,
        },
    }
}

/// Edge 1: an inverted fog range must be rejected by the tool (no Aster mutation).
fn edge_invalid_fog(root: &std::path::Path) -> Result<Value, Box<dyn std::error::Error>> {
    let document_path = root.join("edge-fog-document.json");
    let ledger_path = root.join("edge-fog-ledger.json");
    let mut env = authored_environment();
    env.fog.start_distance = 200.0;
    env.fog.end_distance = 50.0;
    let error = call_mcp_world_tool(
        PLACE_ACTOR_REGION_CAMERA_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger_path,
            "ledger_id": "issue814-edge-fog",
            "request_id": "issue814-edge-fog",
            "requested_by": "litd-editor-issue814-fsv",
            "initial_document": sample_issue918_document(),
            "objects": [],
            "regions": [],
            "camera": null,
            "environment": env
        }),
    )
    .unwrap_err();
    assert!(
        !document_path.exists(),
        "rejected environment must not create a document"
    );
    Ok(json!({
        "name": "invalid_fog_range_rejected",
        "document_created": document_path.exists(),
        "error": error.to_string()
    }))
}

/// Edge 2: minimap generation on an empty-terrain document errors loudly.
fn edge_empty_terrain_minimap() -> Value {
    let document =
        litd_editor::history::EditorDocument::new("calyx://world/empty", "empty-rev-1").unwrap();
    let error = generate_minimap(&document, MinimapSpec::default()).unwrap_err();
    json!({ "name": "empty_terrain_minimap_errors", "error": error.to_string() })
}

/// Edge 3: an out-of-range pixels_per_tile is rejected.
fn edge_invalid_pixels_per_tile(document: &litd_editor::history::EditorDocument) -> Value {
    let error = generate_minimap(document, MinimapSpec { pixels_per_tile: 999 }).unwrap_err();
    json!({ "name": "invalid_pixels_per_tile_rejected", "error": error.to_string() })
}
