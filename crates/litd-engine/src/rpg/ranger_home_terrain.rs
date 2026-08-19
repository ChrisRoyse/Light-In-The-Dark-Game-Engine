//! Validation, fail-closed race legality, and buff-on-tag evaluation for the
//! #1612 home-terrain catalog.

use std::collections::BTreeSet;

use super::ranger_home_terrain_types::{
    ALL_HOME_TERRAIN_IDS, AUTHORED_RACE_IDS, HomeTerrainEvaluation, RANGER_HOME_TERRAIN_CATALOG_ID,
    RANGER_HOME_TERRAIN_MECHANICS_URL, RANGER_HOME_TERRAIN_SOURCE_ISSUE,
    RPG_RANGER_HOME_TERRAIN_SCHEMA, RaceHomeTerrainLegality, RangerHomeTerrainCatalog,
    RangerHomeTerrainReadback, RangerHomeTerrainSpec, TERRAIN_TAG_CITY, authored_race_set,
    named_constraint_map, ranger_access_set, ranger_home_terrain_catalog,
};
use super::serialize_sha256;

use crate::EngineError;

pub fn validate_ranger_home_terrain_catalog(
    catalog: &RangerHomeTerrainCatalog,
) -> Result<RangerHomeTerrainReadback, EngineError> {
    if catalog.schema != RPG_RANGER_HOME_TERRAIN_SCHEMA {
        return invalid(
            "catalog.schema",
            format!("expected {RPG_RANGER_HOME_TERRAIN_SCHEMA}"),
        );
    }
    if catalog.catalog_id != RANGER_HOME_TERRAIN_CATALOG_ID {
        return invalid(
            "catalog.catalog_id",
            format!("expected {RANGER_HOME_TERRAIN_CATALOG_ID}"),
        );
    }
    if catalog.source_issue != RANGER_HOME_TERRAIN_SOURCE_ISSUE {
        return invalid("catalog.source_issue", "must point at issue 1612");
    }
    if catalog.mechanics_source_url != RANGER_HOME_TERRAIN_MECHANICS_URL {
        return invalid(
            "catalog.mechanics_source_url",
            format!("expected {RANGER_HOME_TERRAIN_MECHANICS_URL}"),
        );
    }
    if catalog.terrains.len() != ALL_HOME_TERRAIN_IDS.len() {
        return invalid(
            "catalog.terrains",
            format!(
                "expected {} terrains, found {}",
                ALL_HOME_TERRAIN_IDS.len(),
                catalog.terrains.len()
            ),
        );
    }

    let mut terrain_ids = Vec::new();
    let mut seen_terrains = BTreeSet::new();
    let mut seen_tags = BTreeSet::new();
    for (index, spec) in catalog.terrains.iter().enumerate() {
        validate_terrain(spec, index, &mut seen_terrains, &mut seen_tags)?;
        terrain_ids.push(spec.terrain_id.clone());
    }
    for expected in ALL_HOME_TERRAIN_IDS {
        if !seen_terrains.contains(expected) {
            return invalid(
                "catalog.terrains",
                format!("missing required terrain id {expected}"),
            );
        }
    }

    let authored = authored_race_set();
    let ranger_access = ranger_access_set();
    let named = named_constraint_map();
    let mut seen_races = BTreeSet::new();
    let mut ranger_access_race_count = 0;
    let mut named_constraint_race_count = 0;
    let mut closed_race_count = 0;

    if catalog.race_legality.len() != AUTHORED_RACE_IDS.len() {
        return invalid(
            "catalog.race_legality",
            format!(
                "expected {} authored RaceSpec rows, found {}",
                AUTHORED_RACE_IDS.len(),
                catalog.race_legality.len()
            ),
        );
    }
    for row in &catalog.race_legality {
        let kind = validate_race_row(row, &authored, &ranger_access, &named, &seen_terrains)?;
        if !seen_races.insert(row.race_id.clone()) {
            return invalid(
                "race_legality.race_id",
                format!("duplicate race id {}", row.race_id),
            );
        }
        match kind {
            RaceRowKind::Named => {
                named_constraint_race_count += 1;
                ranger_access_race_count += 1;
            }
            RaceRowKind::FullSeven => ranger_access_race_count += 1,
            RaceRowKind::Closed => closed_race_count += 1,
        }
    }
    for race_id in AUTHORED_RACE_IDS {
        if !seen_races.contains(race_id) {
            return invalid(
                "catalog.race_legality",
                format!("missing authored RaceSpec id {race_id}"),
            );
        }
    }

    let mut readback = RangerHomeTerrainReadback {
        schema: catalog.schema.clone(),
        catalog_id: catalog.catalog_id.clone(),
        source_issue: catalog.source_issue,
        terrain_count: catalog.terrains.len(),
        terrain_ids,
        race_row_count: catalog.race_legality.len(),
        ranger_access_race_count,
        named_constraint_race_count,
        closed_race_count,
        catalog_sha256: String::new(),
    };
    readback.catalog_sha256 = serialize_sha256(catalog)?;
    Ok(readback)
}

pub fn build_ranger_home_terrain_readback() -> Result<RangerHomeTerrainReadback, EngineError> {
    validate_ranger_home_terrain_catalog(&ranger_home_terrain_catalog())
}

/// Fail closed: unknown race/terrain is an error; an illegal pair names the
/// race's explicit `legal_terrain_ids`.
pub fn choose_home_terrain<'a>(
    catalog: &'a RangerHomeTerrainCatalog,
    race_id: &str,
    terrain_id: &str,
) -> Result<&'a RangerHomeTerrainSpec, EngineError> {
    validate_ranger_home_terrain_catalog(catalog)?;
    let spec = catalog
        .terrains
        .iter()
        .find(|row| row.terrain_id == terrain_id)
        .ok_or_else(|| {
            invalid_error(
                "terrain_id",
                format!("unknown home terrain id {terrain_id}"),
            )
        })?;
    let row = catalog
        .race_legality
        .iter()
        .find(|row| row.race_id == race_id)
        .ok_or_else(|| invalid_error("race_id", format!("unknown authored race id {race_id}")))?;
    if !row.legal_terrain_ids.iter().any(|id| id == terrain_id) {
        return invalid(
            "race_legality",
            format!(
                "{race_id} cannot choose {terrain_id}; legal_terrain_ids=[{}]",
                row.legal_terrain_ids.join(", ")
            ),
        );
    }
    Ok(spec)
}

/// Familiarity is active only when `tag` equals the chosen terrain's
/// `terrain_tag`. A city tag never matches a wilderness home.
pub fn evaluate_home_terrain(
    tag: &str,
    chosen_terrain_id: &str,
) -> Result<HomeTerrainEvaluation, EngineError> {
    if tag.trim().is_empty() {
        return invalid("tag", "standing terrain tag must be non-empty");
    }
    let catalog = ranger_home_terrain_catalog();
    validate_ranger_home_terrain_catalog(&catalog)?;
    let spec = catalog
        .terrains
        .iter()
        .find(|row| row.terrain_id == chosen_terrain_id)
        .ok_or_else(|| {
            invalid_error(
                "chosen_terrain_id",
                format!("unknown home terrain id {chosen_terrain_id}"),
            )
        })?;
    Ok(HomeTerrainEvaluation {
        chosen_terrain_id: spec.terrain_id.clone(),
        standing_tag: tag.to_string(),
        terrain_tag: spec.terrain_tag.clone(),
        familiarity_active: tag == spec.terrain_tag && tag != TERRAIN_TAG_CITY,
    })
}

pub fn legal_race_ids_for_terrain(
    catalog: &RangerHomeTerrainCatalog,
    terrain_id: &str,
) -> Result<Vec<String>, EngineError> {
    if !catalog
        .terrains
        .iter()
        .any(|row| row.terrain_id == terrain_id)
    {
        return invalid(
            "terrain_id",
            format!("unknown home terrain id {terrain_id}"),
        );
    }
    Ok(catalog
        .race_legality
        .iter()
        .filter(|row| row.legal_terrain_ids.iter().any(|id| id == terrain_id))
        .map(|row| row.race_id.clone())
        .collect())
}

enum RaceRowKind {
    Named,
    FullSeven,
    Closed,
}

fn validate_terrain(
    spec: &RangerHomeTerrainSpec,
    index: usize,
    seen_terrains: &mut BTreeSet<String>,
    seen_tags: &mut BTreeSet<String>,
) -> Result<(), EngineError> {
    if spec.source_issue != RANGER_HOME_TERRAIN_SOURCE_ISSUE {
        return invalid(
            &format!("catalog.terrains[{index}].source_issue"),
            "must point at issue 1612",
        );
    }
    validate_token(
        &format!("catalog.terrains[{index}].terrain_id"),
        &spec.terrain_id,
    )?;
    if spec.display_name.trim().is_empty() {
        return invalid(
            &format!("catalog.terrains[{index}].display_name"),
            "must be non-empty",
        );
    }
    validate_token(
        &format!("catalog.terrains[{index}].terrain_tag"),
        &spec.terrain_tag,
    )?;
    if spec.terrain_tag == TERRAIN_TAG_CITY {
        return invalid(
            &format!("catalog.terrains[{index}].terrain_tag"),
            "home terrain cannot use the city tag",
        );
    }
    if !seen_terrains.insert(spec.terrain_id.clone()) {
        return invalid(
            "catalog.terrains.terrain_id",
            format!("duplicate terrain id {}", spec.terrain_id),
        );
    }
    if !seen_tags.insert(spec.terrain_tag.clone()) {
        return invalid(
            "catalog.terrains.terrain_tag",
            format!("duplicate terrain tag {}", spec.terrain_tag),
        );
    }
    validate_ability_list(
        &format!("catalog.terrains[{index}].lost_ability_ids"),
        &spec.lost_ability_ids,
    )?;
    validate_ability_list(
        &format!("catalog.terrains[{index}].gained_ability_ids"),
        &spec.gained_ability_ids,
    )?;
    Ok(())
}

fn validate_race_row(
    row: &RaceHomeTerrainLegality,
    authored: &BTreeSet<&str>,
    ranger_access: &BTreeSet<&str>,
    named: &std::collections::BTreeMap<&str, (Vec<String>, String)>,
    seen_terrains: &BTreeSet<String>,
) -> Result<RaceRowKind, EngineError> {
    if !authored.contains(row.race_id.as_str()) {
        return invalid(
            "race_legality.race_id",
            format!(
                "dangling race id {} is not an authored RaceSpec id",
                row.race_id
            ),
        );
    }
    let expected_access = ranger_access.contains(row.race_id.as_str());
    if row.ranger_class_access != expected_access {
        return invalid(
            "race_legality.ranger_class_access",
            format!(
                "{} ranger_class_access={} disagrees with class_specs_fixture_ranger.rs race_access",
                row.race_id, row.ranger_class_access
            ),
        );
    }
    let mut seen_legal = BTreeSet::new();
    for terrain_id in &row.legal_terrain_ids {
        if !seen_terrains.contains(terrain_id) {
            return invalid(
                "race_legality.legal_terrain_ids",
                format!("race {} lists unknown terrain id {terrain_id}", row.race_id),
            );
        }
        if !seen_legal.insert(terrain_id.clone()) {
            return invalid(
                "race_legality.legal_terrain_ids",
                format!(
                    "race {} lists duplicate terrain id {terrain_id}",
                    row.race_id
                ),
            );
        }
    }
    if let Some((expected, source)) = named.get(row.race_id.as_str()) {
        if row.legal_terrain_ids != *expected || row.constraint_source != *source {
            return invalid(
                "race_legality",
                format!(
                    "named constraint for {} must be {source} legal_terrain_ids=[{}]",
                    row.race_id,
                    expected.join(", ")
                ),
            );
        }
        return Ok(RaceRowKind::Named);
    }
    if expected_access {
        let expected: Vec<String> = ALL_HOME_TERRAIN_IDS
            .iter()
            .map(|id| (*id).to_string())
            .collect();
        if row.legal_terrain_ids != expected {
            return invalid(
                "race_legality.legal_terrain_ids",
                format!(
                    "{} is ranger-access without a named #1612 constraint and must list all seven terrains",
                    row.race_id
                ),
            );
        }
        return Ok(RaceRowKind::FullSeven);
    }
    if !row.legal_terrain_ids.is_empty() {
        return invalid(
            "race_legality.legal_terrain_ids",
            format!(
                "{} is outside class_specs_fixture_ranger.rs race_access and must fail closed with empty legal_terrain_ids",
                row.race_id
            ),
        );
    }
    Ok(RaceRowKind::Closed)
}

fn validate_ability_list(field: &str, ids: &[String]) -> Result<(), EngineError> {
    let mut seen = BTreeSet::new();
    for id in ids {
        validate_token(field, id)?;
        if !seen.insert(id.clone()) {
            return invalid(field, format!("duplicate ability id {id}"));
        }
    }
    Ok(())
}

fn validate_token(field: &str, value: &str) -> Result<(), EngineError> {
    if value.is_empty()
        || !value
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '.')
    {
        return invalid(field, format!("invalid token {value:?}"));
    }
    Ok(())
}

fn invalid<T>(field: &str, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(invalid_error(field, reason))
}

fn invalid_error(field: &str, reason: impl Into<String>) -> EngineError {
    EngineError::RpgStatsInvalidConfig {
        field: field.to_string(),
        reason: reason.into(),
    }
}
