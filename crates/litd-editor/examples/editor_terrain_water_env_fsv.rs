//! Issue #808 FSV: water (deep/shallow) + map boundary + environment/skybox.
//!
//! Source of truth: the Aster world-record readback of an [`EditorDocument`] that
//! had water tiles, a map boundary region, and environment/skybox settings
//! authored into it. We author, persist to Aster, read the bytes back, re-parse,
//! and independently reconstruct the water/environment state -- never trusting the
//! in-memory report. Three edge cases assert loud, structured failures.

use std::{fs, path::PathBuf};

use litd_editor::{
    terrain_water_env::{
        EnvironmentSettings, MapBoundary, WaterCell, WaterDepth, apply_water_env_in_world_record,
        read_water_env,
    },
    world_creation::{
        EditorWorldCreationSpec, EditorWorldProperties, EditorWorldRecord,
        create_editor_world_record, parse_world_record, read_world_record, write_world_record,
    },
};
use serde_json::json;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let (fsv_run, path) = litd_editor::fsv_support::artifact_path_from_env(
        "LITD_TERRAIN_WATER_ENV_FSV",
        "issue808_terrain_water_env",
        "manual-fsv.json",
    )?;
    let root = path
        .parent()
        .map(PathBuf::from)
        .ok_or("issue808 FSV output path has no parent")?;
    fs::create_dir_all(&root)?;
    let aster_dir = root.join("aster");

    // ---- Happy path: author water + boundary + environment, persist, read back.
    let mut record = world_record("happy")?;
    let cells = vec![
        WaterCell::new(3, 3, WaterDepth::Deep, 1.5),
        WaterCell::new(4, 3, WaterDepth::Deep, 2.0),
        WaterCell::new(5, 3, WaterDepth::Deep, 1.25),
        WaterCell::new(3, 4, WaterDepth::Shallow, 0.5),
        WaterCell::new(4, 4, WaterDepth::Shallow, 0.75),
    ];
    let environment = EnvironmentSettings {
        skybox_asset_ref: "sky/thera_dusk.ktx2".to_string(),
        ambient_color: [0.2, 0.25, 0.3],
        fog_color: [0.5, 0.6, 0.7],
        fog_near: 8.0,
        fog_far: 96.0,
        fog_density: 0.35,
    };
    let boundary = MapBoundary {
        edge_thickness_tiles: 2,
        boundary_water: true,
    };
    let report = apply_water_env_in_world_record(&mut record, &cells, &environment, boundary)?;

    write_world_record(&aster_dir, &record)?;
    let aster = read_world_record(&aster_dir, &record.spec.calyx_document_id)?
        .ok_or("missing Aster row after write")?;
    let readback_record = parse_world_record(&aster.bytes)?;
    let snapshot = read_water_env(&readback_record.document)?;

    ensure(report.deep_count == 3, "expected 3 deep water tiles")?;
    ensure(report.shallow_count == 2, "expected 2 shallow water tiles")?;
    ensure(
        snapshot.deep_count == 3 && snapshot.shallow_count == 2,
        "Aster readback water depth counts drifted from authoring",
    )?;
    ensure(
        snapshot.skybox_asset_ref == environment.skybox_asset_ref,
        "Aster readback skybox drifted",
    )?;
    ensure(snapshot.boundary_water, "boundary water flag lost on readback")?;
    ensure(
        snapshot.water_cells.iter().all(|cell| match cell.depth {
            WaterDepth::Deep => cell.submersion >= 1.0,
            WaterDepth::Shallow => cell.submersion > 0.0 && cell.submersion < 1.0,
        }),
        "submersion did not match declared depth on readback",
    )?;

    // ---- Edge cases: each must fail loudly with a structured field.
    let empty = edge_error(world_record("empty")?, &[], &environment, boundary)?;
    let out_of_bounds = edge_error(
        world_record("oob")?,
        &[WaterCell::new(999, 999, WaterDepth::Deep, 1.5)],
        &environment,
        boundary,
    )?;
    let depth_mismatch = edge_error(
        world_record("mismatch")?,
        &[WaterCell::new(2, 2, WaterDepth::Deep, 0.5)],
        &environment,
        boundary,
    )?;

    let mut snapshot_json = json!({
        "schema": "litd.issue808.terrain_water_env_fsv.v1",
        "issue": 808,
        "source_of_truth": "Aster world record readback of EditorDocument water objects + environment + boundary region",
        "artifact_path": path,
        "happy_path": {
            "before": {
                "water_level_global": record.spec.properties.water_level,
                "requested_deep": 3,
                "requested_shallow": 2,
                "skybox": environment.skybox_asset_ref,
                "fog": [environment.fog_near, environment.fog_far, environment.fog_density]
            },
            "after": {
                "report": report,
                "aster": {"seq": aster.seq, "sha256": aster.sha256, "bytes": aster.bytes.len()},
                "readback": snapshot
            }
        },
        "edges": [empty, out_of_bounds, depth_mismatch],
        "after": {"artifact": {"exists": false, "bytes": 0}}
    });
    write_document_with_final_state(&path, &mut snapshot_json)?;
    let report_readback = fsv_run.record_json_file(&path)?;
    println!(
        "wrote terrain water/env FSV to {} sha256={}",
        path.display(),
        report_readback.sha256
    );
    println!(
        "happy deep={} shallow={} skybox={} boundary_water={} aster_sha256={}",
        snapshot.deep_count,
        snapshot.shallow_count,
        snapshot.skybox_asset_ref,
        snapshot.boundary_water,
        aster.sha256
    );
    Ok(())
}

fn edge_error(
    mut record: EditorWorldRecord,
    cells: &[WaterCell],
    environment: &EnvironmentSettings,
    boundary: MapBoundary,
) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    match apply_water_env_in_world_record(&mut record, cells, environment, boundary) {
        Ok(_) => Err("edge case unexpectedly succeeded".into()),
        Err(error) => Ok(json!({
            "input_water_tiles": cells.len(),
            "error_code": error.code(),
            "error": error.to_string()
        })),
    }
}

fn world_record(label: &str) -> Result<EditorWorldRecord, Box<dyn std::error::Error>> {
    let spec = EditorWorldCreationSpec {
        calyx_document_id: format!("calyx://world/issue808-water-{label}"),
        revision_id: format!("issue808-water-{label}-rev-1"),
        properties: EditorWorldProperties::default(),
    };
    Ok(create_editor_world_record(spec)?)
}

fn write_document_with_final_state(
    path: &PathBuf,
    document: &mut serde_json::Value,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut expected_len = 0_u64;
    for _ in 0..16 {
        document["after"]["artifact"] = json!({"exists": true, "bytes": expected_len});
        let bytes = serde_json::to_vec_pretty(document)?;
        let actual_len = u64::try_from(bytes.len())?;
        if actual_len == expected_len {
            fs::write(path, &bytes)?;
            let disk_len = fs::metadata(path)?.len();
            ensure(disk_len == expected_len, "FSV artifact byte readback mismatch")?;
            return Ok(());
        }
        expected_len = actual_len;
    }
    Err(format!("FSV artifact byte-count stabilization failed for {}", path.display()).into())
}

fn ensure(condition: bool, message: &str) -> Result<(), Box<dyn std::error::Error>> {
    if condition {
        Ok(())
    } else {
        Err(message.to_string().into())
    }
}
