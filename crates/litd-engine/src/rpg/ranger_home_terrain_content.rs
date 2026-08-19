//! Editor-authored Calyx records for the #1612 home-terrain catalog.
//! Paths: `editor://rpg/ashen_reach/ranger_home_terrain/{id}`.

use serde_json::{Value, json};

use super::ranger_home_terrain::{
    legal_race_ids_for_terrain, validate_ranger_home_terrain_catalog,
};
use super::ranger_home_terrain_types::{
    RPG_RANGER_HOME_TERRAIN_SCHEMA, RangerHomeTerrainCatalog, RangerHomeTerrainSpec,
};
use super::serialize_sha256;
use super::{rpg_authored_payload_without_nulls, validate_rpg_authored_content_records};

use crate::{
    EngineError,
    calyx_content::{EngineContentKind, EngineContentRecord, EngineContentSource},
};

pub fn ranger_home_terrain_content_records(
    catalog: &RangerHomeTerrainCatalog,
) -> Result<Vec<EngineContentRecord>, EngineError> {
    let readback = validate_ranger_home_terrain_catalog(catalog)?;
    let mut records = Vec::with_capacity(catalog.terrains.len() + 1);
    records.push(content_record(
        &catalog.catalog_id,
        "Home Terrain Catalog: Ashen Reach",
        json!({
            "schema": RPG_RANGER_HOME_TERRAIN_SCHEMA,
            "source_issue": catalog.source_issue,
            "content_migration_issue": 1455,
            "surface_kind": "ranger_home_terrain_catalog",
            "catalog_id": catalog.catalog_id,
            "mechanics_source_url": catalog.mechanics_source_url,
            "terrain_count": readback.terrain_count,
            "terrain_ids": readback.terrain_ids,
            "race_row_count": readback.race_row_count,
            "ranger_access_race_count": readback.ranger_access_race_count,
            "named_constraint_race_count": readback.named_constraint_race_count,
            "closed_race_count": readback.closed_race_count,
            "race_legality": catalog.race_legality,
            "catalog_sha256": readback.catalog_sha256,
            "built_in_map_required": false,
            "grants_map_or_minimap": false,
            "grants_gps_markers": false,
        }),
    )?);
    for spec in &catalog.terrains {
        records.push(terrain_record(catalog, spec, &readback.catalog_sha256)?);
    }
    validate_rpg_authored_content_records(&records).map_err(|error| {
        EngineError::RpgStatsInvalidConfig {
            field: "ranger_home_terrain.authored_content".to_string(),
            reason: error.to_string(),
        }
    })?;
    Ok(records)
}

fn terrain_record(
    catalog: &RangerHomeTerrainCatalog,
    spec: &RangerHomeTerrainSpec,
    catalog_sha256: &str,
) -> Result<EngineContentRecord, EngineError> {
    let legal_race_ids = legal_race_ids_for_terrain(catalog, &spec.terrain_id)?;
    content_record(
        &spec.terrain_id,
        &format!("Home Terrain: {}", spec.display_name),
        json!({
            "schema": RPG_RANGER_HOME_TERRAIN_SCHEMA,
            "source_issue": spec.source_issue,
            "content_migration_issue": 1455,
            "surface_kind": "ranger_home_terrain",
            "catalog_id": catalog.catalog_id,
            "terrain_id": spec.terrain_id,
            "display_name": spec.display_name,
            "mechanics_source_url": spec.mechanics_source_url,
            "terrain_tag": spec.terrain_tag,
            "lost_ability_ids": spec.lost_ability_ids,
            "gained_ability_ids": spec.gained_ability_ids,
            "legal_race_ids": legal_race_ids,
            "notes": spec.notes,
            "spec_sha256": serialize_sha256(spec)?,
            "catalog_sha256": catalog_sha256,
            "built_in_map_required": false,
            "grants_map_or_minimap": false,
            "grants_gps_markers": false,
        }),
    )
}

fn content_record(
    id: &str,
    display_name: &str,
    payload: Value,
) -> Result<EngineContentRecord, EngineError> {
    let payload = rpg_authored_payload_without_nulls(payload);
    Ok(EngineContentRecord {
        kind: EngineContentKind::Terrain,
        id: id.to_string(),
        display_name: display_name.to_string(),
        source: EngineContentSource {
            path: format!("editor://rpg/ashen_reach/ranger_home_terrain/{id}"),
            author: "editor_authoring.issue1612.ranger_home_terrain".to_string(),
            source_hash: serialize_sha256(&payload)?,
        },
        payload,
        anchors: Vec::new(),
    })
}
