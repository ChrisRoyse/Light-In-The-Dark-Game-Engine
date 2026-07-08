use std::collections::{BTreeMap, BTreeSet};

use litd_engine::{EngineError, math::Transform};

use crate::history::{EditorDocument, EditorObject};

use super::{GameplayTable, ObjectBaseTemplate, ObjectPropertyDelta, invalid_mcp_object};

const MAX_IDENTIFIER_LEN: usize = 128;
const MAX_PROPERTY_KEY_LEN: usize = 128;
const MAX_PROPERTY_VALUE_LEN: usize = 4096;
const MAX_PROPERTY_COUNT: usize = 512;
const MAX_GAMEPLAY_TABLES: usize = 16;
const MAX_GAMEPLAY_ROWS: usize = 256;
const UNIT_MOVE_SPEED_MIN: u32 = 1;
const UNIT_MOVE_SPEED_MAX: u32 = 522;
const UNIT_HIT_POINTS_MAX: u32 = 1_000_000;
const UNIT_MANA_MAX: u32 = 1_000_000;

pub(super) fn validate_initial_document(
    document: Option<&EditorDocument>,
) -> Result<(), EngineError> {
    if let Some(document) = document {
        document.validate()?;
    }
    Ok(())
}

pub(super) fn validate_base_copy(
    new_object_id: &str,
    rawcode: &str,
    base: &ObjectBaseTemplate,
    overrides: &BTreeMap<String, String>,
) -> Result<(), EngineError> {
    validate_identifier("new_object_id", new_object_id)?;
    validate_rawcode("rawcode", rawcode)?;
    validate_identifier("base.base_object_id", &base.base_object_id)?;
    validate_single_line("base.display_name", &base.display_name)?;
    validate_property_map("base.properties", &base.properties, true)?;
    validate_property_map("overrides", overrides, true)?;
    Ok(())
}

pub(super) fn validate_object_delta(
    object_id: &str,
    delta: &ObjectPropertyDelta,
) -> Result<(), EngineError> {
    validate_identifier("object_id", object_id)?;
    if delta.set_kind.is_none()
        && delta.upsert_properties.is_empty()
        && delta.remove_properties.is_empty()
    {
        return Err(invalid_mcp_object(
            "delta",
            "at least one kind, upsert, or remove operation is required",
        ));
    }
    validate_property_map("delta.upsert_properties", &delta.upsert_properties, true)?;
    let mut removals = BTreeSet::new();
    for key in &delta.remove_properties {
        validate_property_key("delta.remove_properties", key)?;
        reject_reserved_property("delta.remove_properties", key)?;
        if !removals.insert(key.as_str()) {
            return Err(invalid_mcp_object(
                "delta.remove_properties",
                format!("duplicate remove key {key}"),
            ));
        }
        if delta.upsert_properties.contains_key(key) {
            return Err(invalid_mcp_object(
                "delta",
                format!("{key} cannot be both upserted and removed"),
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_gameplay_tables(tables: &[GameplayTable]) -> Result<(), EngineError> {
    if tables.is_empty() || tables.len() > MAX_GAMEPLAY_TABLES {
        return Err(invalid_mcp_object(
            "gameplay.tables",
            format!("table count must be in 1..={MAX_GAMEPLAY_TABLES}"),
        ));
    }
    let mut table_ids = BTreeSet::new();
    for table in tables {
        validate_key_component("gameplay.table_id", &table.table_id)?;
        validate_single_line("gameplay.category", &table.category)?;
        if !table_ids.insert(table.table_id.as_str()) {
            return Err(invalid_mcp_object(
                "gameplay.table_id",
                format!("duplicate table {}", table.table_id),
            ));
        }
        if table.rows.is_empty() || table.rows.len() > MAX_GAMEPLAY_ROWS {
            return Err(invalid_mcp_object(
                "gameplay.rows",
                format!("row count must be in 1..={MAX_GAMEPLAY_ROWS}"),
            ));
        }
        let mut row_ids = BTreeSet::new();
        for row in &table.rows {
            validate_key_component("gameplay.row_id", &row.row_id)?;
            if !row_ids.insert(row.row_id.as_str()) {
                return Err(invalid_mcp_object(
                    "gameplay.row_id",
                    format!("duplicate row {} in {}", row.row_id, table.table_id),
                ));
            }
            validate_property_map("gameplay.row.fields", &row.fields, false)?;
        }
    }
    Ok(())
}

pub(super) fn validate_single_line(field: &str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty()
        || value.len() > MAX_PROPERTY_VALUE_LEN
        || value.contains(['\n', '\r', '\t'])
    {
        return Err(invalid_mcp_object(
            field,
            "value must be non-empty bounded single-line text",
        ));
    }
    Ok(())
}

pub(super) fn validate_identifier(field: &str, value: &str) -> Result<(), EngineError> {
    validate_single_line(field, value)?;
    if value.len() > MAX_IDENTIFIER_LEN {
        return Err(invalid_mcp_object(
            field,
            format!("identifier must be at most {MAX_IDENTIFIER_LEN} bytes"),
        ));
    }
    Ok(())
}

pub(super) fn gameplay_table_object_id(table_id: &str) -> String {
    format!("gameplay.table.{table_id}")
}

pub fn sample_issue919_document() -> EditorDocument {
    let mut document = EditorDocument::new(
        "calyx://world/issue919-mcp-objects",
        "issue919-object-rev-1",
    )
    .expect("issue919 sample document must validate");
    document
        .upsert_object(
            EditorObject::new("unit.issue919.seed", "Unit", None, Transform::IDENTITY)
                .with_property("object.rawcode", "uS19")
                .with_property("object.display_name", "Seed Footman")
                .with_property("stats.hit_points", "420"),
        )
        .expect("issue919 sample object must validate");
    document
}

fn validate_property_map(
    field: &str,
    properties: &BTreeMap<String, String>,
    reject_reserved: bool,
) -> Result<(), EngineError> {
    if properties.len() > MAX_PROPERTY_COUNT {
        return Err(invalid_mcp_object(
            field,
            format!("property count must be at most {MAX_PROPERTY_COUNT}"),
        ));
    }
    for (key, value) in properties {
        validate_property_key(field, key)?;
        if reject_reserved {
            reject_reserved_property(field, key)?;
        }
        validate_single_line(field, value)?;
        validate_known_property_value(field, key, value)?;
    }
    Ok(())
}

fn validate_known_property_value(field: &str, key: &str, value: &str) -> Result<(), EngineError> {
    match key {
        "stats.move_speed" => {
            validate_u32_range(field, key, value, UNIT_MOVE_SPEED_MIN, UNIT_MOVE_SPEED_MAX)
        }
        "stats.hit_points" => validate_u32_range(field, key, value, 1, UNIT_HIT_POINTS_MAX),
        "stats.mana" => validate_u32_range(field, key, value, 0, UNIT_MANA_MAX),
        "abilities.normal" | "abilities.hero" => validate_ability_list(field, key, value),
        "ability.primary" => validate_identifier(key, value),
        "art.model" => validate_model_path(field, key, value),
        _ => Ok(()),
    }
}

fn validate_u32_range(
    field: &str,
    key: &str,
    value: &str,
    min: u32,
    max: u32,
) -> Result<(), EngineError> {
    let parsed = value.parse::<u32>().map_err(|_| {
        invalid_mcp_object(
            format!("{field}.{key}"),
            format!("{key} must be an integer in {min}..={max}"),
        )
    })?;
    if parsed < min || parsed > max {
        return Err(invalid_mcp_object(
            format!("{field}.{key}"),
            format!("{key} must be in {min}..={max}; got {parsed}"),
        ));
    }
    Ok(())
}

fn validate_ability_list(field: &str, key: &str, value: &str) -> Result<(), EngineError> {
    let abilities = value
        .split([',', '|'])
        .map(str::trim)
        .filter(|ability| !ability.is_empty())
        .collect::<Vec<_>>();
    if abilities.is_empty() {
        return Err(invalid_mcp_object(
            format!("{field}.{key}"),
            "ability list must contain at least one ability id",
        ));
    }
    let mut unique = BTreeSet::new();
    for ability in abilities {
        validate_identifier(key, ability)?;
        if !unique.insert(ability) {
            return Err(invalid_mcp_object(
                format!("{field}.{key}"),
                format!("duplicate ability id {ability}"),
            ));
        }
    }
    Ok(())
}

fn validate_model_path(field: &str, key: &str, value: &str) -> Result<(), EngineError> {
    let lower = value.to_ascii_lowercase();
    if !(lower.ends_with(".mdl") || lower.ends_with(".glb") || lower.ends_with(".gltf")) {
        return Err(invalid_mcp_object(
            format!("{field}.{key}"),
            "model path must end in .mdl, .glb, or .gltf",
        ));
    }
    Ok(())
}

fn validate_property_key(field: &str, key: &str) -> Result<(), EngineError> {
    if key.trim().is_empty()
        || key.len() > MAX_PROPERTY_KEY_LEN
        || !key.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return Err(invalid_mcp_object(
            field,
            "property keys must be non-empty bounded printable ASCII",
        ));
    }
    Ok(())
}

fn validate_key_component(field: &str, value: &str) -> Result<(), EngineError> {
    validate_identifier(field, value)?;
    if !value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return Err(invalid_mcp_object(
            field,
            "key components must use ASCII letters, digits, hyphen, or underscore",
        ));
    }
    Ok(())
}

fn validate_rawcode(field: &str, value: &str) -> Result<(), EngineError> {
    if value.len() != 4 || !value.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(invalid_mcp_object(
            field,
            "rawcode must be exactly four printable ASCII bytes",
        ));
    }
    Ok(())
}

fn reject_reserved_property(field: &str, key: &str) -> Result<(), EngineError> {
    if matches!(
        key,
        "object.base_id" | "object.rawcode" | "object.display_name" | "object.category"
    ) {
        return Err(invalid_mcp_object(
            field,
            format!("{key} is reserved for object tool provenance"),
        ));
    }
    Ok(())
}
