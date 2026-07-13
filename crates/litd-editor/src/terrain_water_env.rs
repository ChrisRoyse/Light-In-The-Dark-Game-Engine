//! Issue #808: water (deep/shallow) + map boundary + environment/skybox authoring.
//!
//! WC3 terrain parity: paint water at two depths (shallow shore vs deep water),
//! frame the playable map with a camera boundary, and set the environment skybox
//! and fog. All state is authored into the existing [`EditorDocument`] source of
//! truth (water tiles become `Water` objects, the environment becomes a singleton
//! `Environment` object, and the boundary becomes a `map_boundary` region) so it
//! round-trips through the Aster world record with no side store.

use std::collections::{BTreeMap, BTreeSet};

use litd_engine::{
    EngineError,
    math::{Transform, Vec3},
};
use serde::{Deserialize, Serialize};

use crate::{
    history::{EditorDocument, EditorObject, EditorRegion, stable_fingerprint},
    world_creation::{EditorWorldRecord, validate_world_record},
};

pub const WATER_OBJECT_KIND: &str = "Water";
pub const ENVIRONMENT_OBJECT_KIND: &str = "Environment";
pub const ENVIRONMENT_OBJECT_ID: &str = "environment";
pub const MAP_BOUNDARY_REGION_ID: &str = "map_boundary";
pub const WORLD_ROOT_OBJECT_ID: &str = "world";

pub const WATER_DEPTH_PROPERTY: &str = "water.depth";
pub const WATER_TILE_X_PROPERTY: &str = "water.tile_x";
pub const WATER_TILE_Z_PROPERTY: &str = "water.tile_z";
pub const WATER_SURFACE_HEIGHT_PROPERTY: &str = "water.surface_height";
pub const WATER_SUBMERSION_PROPERTY: &str = "water.submersion";

pub const ENV_SKYBOX_PROPERTY: &str = "environment.skybox_asset_ref";
pub const ENV_AMBIENT_PROPERTY: &str = "environment.ambient_color";
pub const ENV_FOG_COLOR_PROPERTY: &str = "environment.fog_color";
pub const ENV_FOG_NEAR_PROPERTY: &str = "environment.fog_near";
pub const ENV_FOG_FAR_PROPERTY: &str = "environment.fog_far";
pub const ENV_FOG_DENSITY_PROPERTY: &str = "environment.fog_density";

pub const BOUNDARY_WATER_PROPERTY: &str = "boundary.water";
pub const BOUNDARY_THICKNESS_PROPERTY: &str = "boundary.edge_thickness_tiles";
pub const BOUNDARY_KIND_PROPERTY: &str = "kind";

/// A `Deep` water tile submerges the terrain floor by at least this many world
/// units; anything shallower is shore (`Shallow`) water. This threshold is what
/// makes the deep/shallow classification a checkable invariant during FSV.
pub const DEEP_MIN_SUBMERSION: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaterDepth {
    Shallow,
    Deep,
}

impl WaterDepth {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shallow => "shallow",
            Self::Deep => "deep",
        }
    }

    pub fn parse(value: &str) -> Result<Self, EngineError> {
        match value {
            "shallow" => Ok(Self::Shallow),
            "deep" => Ok(Self::Deep),
            other => invalid_water(
                "water.depth",
                format!("unknown water depth {other}; expected shallow or deep"),
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WaterCell {
    pub tile_x: i32,
    pub tile_z: i32,
    pub depth: WaterDepth,
    pub surface_height: f32,
}

impl WaterCell {
    pub fn new(tile_x: i32, tile_z: i32, depth: WaterDepth, surface_height: f32) -> Self {
        Self {
            tile_x,
            tile_z,
            depth,
            surface_height,
        }
    }

    pub fn object_id(&self) -> String {
        format!("water_{}_{}", self.tile_x, self.tile_z)
    }

    fn validate(&self) -> Result<(), EngineError> {
        if !self.surface_height.is_finite() {
            return invalid_water("water.surface_height", "water surface height must be finite");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentSettings {
    pub skybox_asset_ref: String,
    pub ambient_color: [f32; 3],
    pub fog_color: [f32; 3],
    pub fog_near: f32,
    pub fog_far: f32,
    pub fog_density: f32,
}

impl EnvironmentSettings {
    fn validate(&self) -> Result<(), EngineError> {
        if self.skybox_asset_ref.trim().is_empty() {
            return invalid_water("environment.skybox", "skybox asset ref must be non-empty");
        }
        validate_color("environment.ambient_color", &self.ambient_color)?;
        validate_color("environment.fog_color", &self.fog_color)?;
        if !self.fog_near.is_finite() || self.fog_near < 0.0 {
            return invalid_water("environment.fog_near", "fog near must be finite and >= 0");
        }
        if !self.fog_far.is_finite() || self.fog_far <= self.fog_near {
            return invalid_water("environment.fog_far", "fog far must be greater than fog near");
        }
        if !self.fog_density.is_finite() || !(0.0..=1.0).contains(&self.fog_density) {
            return invalid_water("environment.fog_density", "fog density must be within 0..=1");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MapBoundary {
    pub edge_thickness_tiles: u32,
    pub boundary_water: bool,
}

impl MapBoundary {
    fn validate(&self, width_tiles: u32, height_tiles: u32) -> Result<(), EngineError> {
        if self.edge_thickness_tiles == 0 {
            return invalid_water(
                "boundary.edge_thickness_tiles",
                "map boundary thickness must be at least one tile",
            );
        }
        let min_span = self.edge_thickness_tiles.saturating_mul(2);
        if width_tiles <= min_span || height_tiles <= min_span {
            return invalid_water(
                "boundary.edge_thickness_tiles",
                format!(
                    "boundary thickness {} leaves no interior in a {width_tiles}x{height_tiles} map",
                    self.edge_thickness_tiles
                ),
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WaterEnvReport {
    pub before_fingerprint: String,
    pub after_fingerprint: String,
    pub water_cell_count: usize,
    pub deep_count: usize,
    pub shallow_count: usize,
    pub water_object_ids: Vec<String>,
    pub environment_object_id: String,
    pub boundary_region_id: String,
    pub boundary_water: bool,
    pub map_width_tiles: u32,
    pub map_height_tiles: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WaterEnvSnapshot {
    pub water_cells: Vec<WaterCellReadback>,
    pub deep_count: usize,
    pub shallow_count: usize,
    pub skybox_asset_ref: String,
    pub fog_near: f32,
    pub fog_far: f32,
    pub boundary_water: bool,
    pub boundary_thickness_tiles: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WaterCellReadback {
    pub tile_x: i32,
    pub tile_z: i32,
    pub depth: WaterDepth,
    pub surface_height: f32,
    pub submersion: f32,
}

/// Author water + boundary + environment into a full world record, refreshing the
/// record fingerprint/summary so it re-validates and round-trips through Aster.
pub fn apply_water_env_in_world_record(
    record: &mut EditorWorldRecord,
    water_cells: &[WaterCell],
    environment: &EnvironmentSettings,
    boundary: MapBoundary,
) -> Result<WaterEnvReport, EngineError> {
    let report = apply_water_env(&mut record.document, water_cells, environment, boundary)?;
    record.document_fingerprint = stable_fingerprint(&record.document)?;
    record.summary = format!(
        "world={} water_cells={} deep={} shallow={} skybox={} fingerprint={}",
        record.spec.properties.display_name,
        report.water_cell_count,
        report.deep_count,
        report.shallow_count,
        environment.skybox_asset_ref,
        record.document_fingerprint
    );
    validate_world_record(record)?;
    Ok(report)
}

/// Author water + boundary + environment directly into a document.
pub fn apply_water_env(
    document: &mut EditorDocument,
    water_cells: &[WaterCell],
    environment: &EnvironmentSettings,
    boundary: MapBoundary,
) -> Result<WaterEnvReport, EngineError> {
    document.validate()?;
    if water_cells.is_empty() {
        return invalid_water("water.cells", "at least one water cell must be authored");
    }
    if !document.objects.contains_key(WORLD_ROOT_OBJECT_ID) {
        return invalid_water(
            "document.world",
            "document must contain root object 'world'",
        );
    }
    let width = document.world_properties.width_tiles;
    let height = document.world_properties.height_tiles;
    environment.validate()?;
    boundary.validate(width, height)?;

    let before_fingerprint = stable_fingerprint(document)?;
    let mut next = document.clone();
    let mut seen = BTreeSet::new();
    let mut water_object_ids = Vec::new();
    let mut deep_count = 0;
    let mut shallow_count = 0;

    for cell in water_cells {
        cell.validate()?;
        if !within_playable_bounds(&next, cell.tile_x, cell.tile_z) {
            return invalid_water(
                "water.bounds",
                format!(
                    "water tile {},{} is outside the playable bounds",
                    cell.tile_x, cell.tile_z
                ),
            );
        }
        if !seen.insert((cell.tile_x, cell.tile_z)) {
            return invalid_water(
                "water.duplicate",
                format!("duplicate water tile {},{}", cell.tile_x, cell.tile_z),
            );
        }
        let floor = terrain_floor(&next, cell.tile_x, cell.tile_z)?;
        let submersion = cell.surface_height - floor;
        classify_and_check(cell.depth, submersion)?;
        match cell.depth {
            WaterDepth::Deep => deep_count += 1,
            WaterDepth::Shallow => shallow_count += 1,
        }
        let object = water_object(cell, submersion);
        let object_id = object.id.clone();
        next.upsert_object(object)?;
        water_object_ids.push(object_id);
    }

    next.upsert_object(environment_object(environment))?;
    next.upsert_region(boundary_region(width, height, boundary))?;
    next.validate()?;

    let after_fingerprint = stable_fingerprint(&next)?;
    if before_fingerprint == after_fingerprint {
        return invalid_water("document.no_change", "water/env authoring changed nothing");
    }
    water_object_ids.sort();
    *document = next;
    Ok(WaterEnvReport {
        before_fingerprint,
        after_fingerprint,
        water_cell_count: water_cells.len(),
        deep_count,
        shallow_count,
        water_object_ids,
        environment_object_id: ENVIRONMENT_OBJECT_ID.to_string(),
        boundary_region_id: MAP_BOUNDARY_REGION_ID.to_string(),
        boundary_water: boundary.boundary_water,
        map_width_tiles: width,
        map_height_tiles: height,
    })
}

/// Independently reconstruct the authored water/environment/boundary state from a
/// document. This is the readback side of FSV: it never trusts the report.
pub fn read_water_env(document: &EditorDocument) -> Result<WaterEnvSnapshot, EngineError> {
    let mut water_cells = Vec::new();
    let mut deep_count = 0;
    let mut shallow_count = 0;
    for object in document.objects.values() {
        if object.kind != WATER_OBJECT_KIND {
            continue;
        }
        let depth = WaterDepth::parse(require_property(object, WATER_DEPTH_PROPERTY)?)?;
        match depth {
            WaterDepth::Deep => deep_count += 1,
            WaterDepth::Shallow => shallow_count += 1,
        }
        water_cells.push(WaterCellReadback {
            tile_x: parse_i32(object, WATER_TILE_X_PROPERTY)?,
            tile_z: parse_i32(object, WATER_TILE_Z_PROPERTY)?,
            depth,
            surface_height: parse_f32(object, WATER_SURFACE_HEIGHT_PROPERTY)?,
            submersion: parse_f32(object, WATER_SUBMERSION_PROPERTY)?,
        });
    }
    water_cells.sort_by(|left, right| {
        (left.tile_x, left.tile_z).cmp(&(right.tile_x, right.tile_z))
    });

    let environment = document
        .objects
        .get(ENVIRONMENT_OBJECT_ID)
        .ok_or_else(|| water_error("readback.environment", "missing environment object"))?;
    let boundary = document
        .regions
        .get(MAP_BOUNDARY_REGION_ID)
        .ok_or_else(|| water_error("readback.boundary", "missing map boundary region"))?;

    Ok(WaterEnvSnapshot {
        water_cells,
        deep_count,
        shallow_count,
        skybox_asset_ref: require_property(environment, ENV_SKYBOX_PROPERTY)?.to_string(),
        fog_near: parse_f32(environment, ENV_FOG_NEAR_PROPERTY)?,
        fog_far: parse_f32(environment, ENV_FOG_FAR_PROPERTY)?,
        boundary_water: require_region_property(boundary, BOUNDARY_WATER_PROPERTY)? == "true",
        boundary_thickness_tiles: require_region_property(boundary, BOUNDARY_THICKNESS_PROPERTY)?
            .parse::<u32>()
            .map_err(|error| {
                water_error("readback.boundary_thickness", error.to_string())
            })?,
    })
}

fn classify_and_check(depth: WaterDepth, submersion: f32) -> Result<(), EngineError> {
    if submersion <= 0.0 {
        return invalid_water(
            "water.submersion",
            format!("water surface must sit above the terrain floor (submersion {submersion:.3})"),
        );
    }
    let derived = if submersion >= DEEP_MIN_SUBMERSION {
        WaterDepth::Deep
    } else {
        WaterDepth::Shallow
    };
    if derived != depth {
        return invalid_water(
            "water.depth_mismatch",
            format!(
                "submersion {submersion:.3} classifies as {} but cell declares {}",
                derived.as_str(),
                depth.as_str()
            ),
        );
    }
    Ok(())
}

fn water_object(cell: &WaterCell, submersion: f32) -> EditorObject {
    let mut object = EditorObject::new(
        cell.object_id(),
        WATER_OBJECT_KIND,
        Some(WORLD_ROOT_OBJECT_ID.to_string()),
        Transform::from_translation(Vec3::new(
            cell.tile_x as f32,
            cell.surface_height,
            cell.tile_z as f32,
        )),
    );
    object.properties = BTreeMap::from([
        (WATER_DEPTH_PROPERTY.to_string(), cell.depth.as_str().to_string()),
        (WATER_TILE_X_PROPERTY.to_string(), cell.tile_x.to_string()),
        (WATER_TILE_Z_PROPERTY.to_string(), cell.tile_z.to_string()),
        (
            WATER_SURFACE_HEIGHT_PROPERTY.to_string(),
            format!("{:.6}", cell.surface_height),
        ),
        (WATER_SUBMERSION_PROPERTY.to_string(), format!("{submersion:.6}")),
    ]);
    object
}

fn environment_object(environment: &EnvironmentSettings) -> EditorObject {
    let mut object = EditorObject::new(
        ENVIRONMENT_OBJECT_ID,
        ENVIRONMENT_OBJECT_KIND,
        Some(WORLD_ROOT_OBJECT_ID.to_string()),
        Transform::IDENTITY,
    );
    object.properties = BTreeMap::from([
        (
            ENV_SKYBOX_PROPERTY.to_string(),
            environment.skybox_asset_ref.clone(),
        ),
        (ENV_AMBIENT_PROPERTY.to_string(), color_string(&environment.ambient_color)),
        (ENV_FOG_COLOR_PROPERTY.to_string(), color_string(&environment.fog_color)),
        (ENV_FOG_NEAR_PROPERTY.to_string(), format!("{:.6}", environment.fog_near)),
        (ENV_FOG_FAR_PROPERTY.to_string(), format!("{:.6}", environment.fog_far)),
        (
            ENV_FOG_DENSITY_PROPERTY.to_string(),
            format!("{:.6}", environment.fog_density),
        ),
    ]);
    object
}

fn boundary_region(width: u32, height: u32, boundary: MapBoundary) -> EditorRegion {
    EditorRegion {
        id: MAP_BOUNDARY_REGION_ID.to_string(),
        name: "Map Boundary".to_string(),
        center: Vec3::new(width as f32 * 0.5, 0.0, height as f32 * 0.5),
        half_extents: Vec3::new(width as f32 * 0.5, 1.0, height as f32 * 0.5),
        properties: BTreeMap::from([
            (BOUNDARY_KIND_PROPERTY.to_string(), "map_boundary".to_string()),
            (
                BOUNDARY_WATER_PROPERTY.to_string(),
                boundary.boundary_water.to_string(),
            ),
            (
                BOUNDARY_THICKNESS_PROPERTY.to_string(),
                boundary.edge_thickness_tiles.to_string(),
            ),
        ]),
    }
}

fn within_playable_bounds(document: &EditorDocument, tile_x: i32, tile_z: i32) -> bool {
    let bounds = &document.world_properties.playable_bounds;
    tile_x >= bounds.min_tile_x
        && tile_x < bounds.max_tile_x_exclusive
        && tile_z >= bounds.min_tile_z
        && tile_z < bounds.max_tile_z_exclusive
}

fn terrain_floor(document: &EditorDocument, tile_x: i32, tile_z: i32) -> Result<f32, EngineError> {
    document
        .terrain_cells
        .values()
        .find(|cell| cell.tile_x == tile_x && cell.tile_z == tile_z)
        .map(|cell| cell.height)
        .ok_or_else(|| {
            water_error(
                "water.terrain",
                format!("no terrain cell under water tile {tile_x},{tile_z}"),
            )
        })
}

fn color_string(color: &[f32; 3]) -> String {
    format!("{:.6},{:.6},{:.6}", color[0], color[1], color[2])
}

fn validate_color(field: &str, color: &[f32; 3]) -> Result<(), EngineError> {
    for component in color {
        if !component.is_finite() || !(0.0..=1.0).contains(component) {
            return invalid_water(field, "color components must be within 0..=1");
        }
    }
    Ok(())
}

fn require_property<'a>(object: &'a EditorObject, key: &str) -> Result<&'a str, EngineError> {
    object
        .properties
        .get(key)
        .map(String::as_str)
        .ok_or_else(|| water_error("readback.property", format!("object missing property {key}")))
}

fn require_region_property<'a>(
    region: &'a EditorRegion,
    key: &str,
) -> Result<&'a str, EngineError> {
    region
        .properties
        .get(key)
        .map(String::as_str)
        .ok_or_else(|| water_error("readback.region_property", format!("region missing {key}")))
}

fn parse_i32(object: &EditorObject, key: &str) -> Result<i32, EngineError> {
    require_property(object, key)?
        .parse::<i32>()
        .map_err(|error| water_error("readback.i32", format!("{key}: {error}")))
}

fn parse_f32(object: &EditorObject, key: &str) -> Result<f32, EngineError> {
    require_property(object, key)?
        .parse::<f32>()
        .map_err(|error| water_error("readback.f32", format!("{key}: {error}")))
}

pub(crate) fn invalid_water<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(water_error(field, reason))
}

pub(crate) fn water_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.terrain_water_env.{}", field.into()),
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "terrain_water_env_tests.rs"]
mod tests;
