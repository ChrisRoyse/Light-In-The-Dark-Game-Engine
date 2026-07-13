use crate::world_creation::{
    EditorWorldCreationSpec, EditorWorldProperties, create_editor_world_record,
};

use super::*;

fn test_record() -> EditorWorldRecord {
    let spec = EditorWorldCreationSpec {
        calyx_document_id: "calyx://world/issue808-water".to_string(),
        revision_id: "issue808-water-rev-1".to_string(),
        properties: EditorWorldProperties::default(),
    };
    create_editor_world_record(spec).expect("world record")
}

fn sample_environment() -> EnvironmentSettings {
    EnvironmentSettings {
        skybox_asset_ref: "sky/thera_dusk.ktx2".to_string(),
        ambient_color: [0.2, 0.25, 0.3],
        fog_color: [0.5, 0.6, 0.7],
        fog_near: 8.0,
        fog_far: 64.0,
        fog_density: 0.3,
    }
}

fn sample_boundary() -> MapBoundary {
    MapBoundary {
        edge_thickness_tiles: 2,
        boundary_water: true,
    }
}

#[test]
fn authors_and_reads_back_deep_and_shallow_water() {
    let mut record = test_record();
    let cells = vec![
        WaterCell::new(3, 3, WaterDepth::Deep, 1.5),
        WaterCell::new(4, 3, WaterDepth::Deep, 2.0),
        WaterCell::new(3, 4, WaterDepth::Shallow, 0.5),
    ];
    let report = apply_water_env_in_world_record(
        &mut record,
        &cells,
        &sample_environment(),
        sample_boundary(),
    )
    .expect("apply water env");
    assert_eq!(report.water_cell_count, 3);
    assert_eq!(report.deep_count, 2);
    assert_eq!(report.shallow_count, 1);
    assert_ne!(report.before_fingerprint, report.after_fingerprint);

    let snapshot = read_water_env(&record.document).expect("readback");
    assert_eq!(snapshot.deep_count, 2);
    assert_eq!(snapshot.shallow_count, 1);
    assert_eq!(snapshot.skybox_asset_ref, "sky/thera_dusk.ktx2");
    assert!(snapshot.boundary_water);
    assert_eq!(snapshot.boundary_thickness_tiles, 2);
    let shallow = snapshot
        .water_cells
        .iter()
        .find(|cell| cell.depth == WaterDepth::Shallow)
        .expect("shallow cell");
    assert!(shallow.submersion > 0.0 && shallow.submersion < DEEP_MIN_SUBMERSION);
}

#[test]
fn rejects_empty_water_cells() {
    let mut record = test_record();
    let error =
        apply_water_env_in_world_record(&mut record, &[], &sample_environment(), sample_boundary())
            .expect_err("empty water must fail");
    assert!(
        error
            .to_string()
            .contains("at least one water cell must be authored"),
        "unexpected error: {error}"
    );
}

#[test]
fn rejects_water_outside_playable_bounds() {
    let mut record = test_record();
    let cells = vec![WaterCell::new(999, 999, WaterDepth::Deep, 1.5)];
    let error = apply_water_env_in_world_record(
        &mut record,
        &cells,
        &sample_environment(),
        sample_boundary(),
    )
    .expect_err("out of bounds water must fail");
    assert!(
        error.to_string().contains("outside the playable bounds"),
        "unexpected error: {error}"
    );
}

#[test]
fn rejects_depth_classification_mismatch() {
    let mut record = test_record();
    // Declares Deep but only submerges 0.5 units -> shallow classification.
    let cells = vec![WaterCell::new(2, 2, WaterDepth::Deep, 0.5)];
    let error = apply_water_env_in_world_record(
        &mut record,
        &cells,
        &sample_environment(),
        sample_boundary(),
    )
    .expect_err("depth mismatch must fail");
    assert!(
        error.to_string().contains("classifies as shallow"),
        "unexpected error: {error}"
    );
}

#[test]
fn rejects_duplicate_water_tile() {
    let mut record = test_record();
    let cells = vec![
        WaterCell::new(5, 5, WaterDepth::Shallow, 0.5),
        WaterCell::new(5, 5, WaterDepth::Deep, 1.5),
    ];
    let error = apply_water_env_in_world_record(
        &mut record,
        &cells,
        &sample_environment(),
        sample_boundary(),
    )
    .expect_err("duplicate tile must fail");
    assert!(
        error.to_string().contains("duplicate water tile"),
        "unexpected error: {error}"
    );
}

#[test]
fn rejects_invalid_environment() {
    let mut record = test_record();
    let cells = vec![WaterCell::new(1, 1, WaterDepth::Shallow, 0.5)];
    let mut env = sample_environment();
    env.fog_far = env.fog_near; // far must exceed near
    let error = apply_water_env_in_world_record(&mut record, &cells, &env, sample_boundary())
        .expect_err("invalid fog must fail");
    assert!(
        error
            .to_string()
            .contains("fog far must be greater than fog near"),
        "unexpected error: {error}"
    );
}

#[test]
fn rejects_boundary_with_no_interior() {
    let mut record = test_record();
    let cells = vec![WaterCell::new(1, 1, WaterDepth::Shallow, 0.5)];
    let boundary = MapBoundary {
        edge_thickness_tiles: 40,
        boundary_water: false,
    };
    let error =
        apply_water_env_in_world_record(&mut record, &cells, &sample_environment(), boundary)
            .expect_err("oversized boundary must fail");
    assert!(
        error.to_string().contains("leaves no interior"),
        "unexpected error: {error}"
    );
}
