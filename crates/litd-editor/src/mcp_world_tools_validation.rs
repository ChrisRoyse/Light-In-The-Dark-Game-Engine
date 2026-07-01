use std::collections::BTreeSet;

use litd_engine::{
    EngineError,
    math::{Transform, Vec3},
};

use crate::{
    history::EditorDocument,
    world_creation::{
        EditorPlayableBounds, EditorWorldCreationSpec, EditorWorldProperties,
        create_editor_world_record,
    },
};

use super::{WorldStartLocation, invalid_mcp_world};

pub(super) fn validate_initial_document(
    document: Option<&EditorDocument>,
) -> Result<(), EngineError> {
    if let Some(document) = document {
        document.validate()?;
    }
    Ok(())
}

pub(super) fn validate_start_locations(starts: &[WorldStartLocation]) -> Result<(), EngineError> {
    if starts.is_empty() {
        return Err(invalid_mcp_world(
            "starts",
            "at least one start location is required",
        ));
    }
    let mut players = BTreeSet::new();
    let mut objects = BTreeSet::new();
    for start in starts {
        validate_single_line("start.player_id", &start.player_id)?;
        validate_single_line("start.object_id", &start.object_id)?;
        if !players.insert(start.player_id.as_str()) {
            return Err(invalid_mcp_world(
                "start.player_id",
                format!("duplicate player id {}", start.player_id),
            ));
        }
        if !objects.insert(start.object_id.as_str()) {
            return Err(invalid_mcp_world(
                "start.object_id",
                format!("duplicate object id {}", start.object_id),
            ));
        }
        if !start.position.is_finite() || !start.yaw_radians.is_finite() {
            return Err(invalid_mcp_world(
                "start.transform",
                "position and yaw must be finite",
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_single_line(field: &str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty() || value.contains(['\n', '\r', '\t']) {
        return Err(invalid_mcp_world(
            field,
            "value must be non-empty single-line text",
        ));
    }
    Ok(())
}

pub fn sample_issue918_document() -> EditorDocument {
    let spec = EditorWorldCreationSpec {
        calyx_document_id: "calyx://world/issue918-mcp-world".to_string(),
        revision_id: "issue918-world-rev-1".to_string(),
        properties: EditorWorldProperties {
            display_name: "Issue 918 MCP World".to_string(),
            description: "Known world document for terrain/world MCP FSV".to_string(),
            width_tiles: 4,
            height_tiles: 4,
            initial_tile_id: "tile.ashen_grass.default".to_string(),
            initial_cliff_type: "cliff.natural".to_string(),
            random_height_seed: Some(918),
            playable_bounds: EditorPlayableBounds {
                min_tile_x: 0,
                min_tile_z: 0,
                max_tile_x_exclusive: 4,
                max_tile_z_exclusive: 4,
            },
            ..EditorWorldProperties::default()
        },
    };
    let mut document = create_editor_world_record(spec)
        .expect("issue918 sample world must validate")
        .document;
    document
        .upsert_object(crate::history::EditorObject::new(
            "unit.issue918.builder",
            "Unit",
            None,
            Transform::from_translation(Vec3::new(1.0, 0.0, 1.0)),
        ))
        .expect("issue918 sample unit must validate");
    document
}
