use std::collections::{BTreeMap, BTreeSet};

use litd_engine::{EngineError, math::Transform};

use crate::history::{EditorDocument, EditorObject};
// Single source of truth for the WC3 enum/flag allowed-value sets: the SAME constants the
// lowering-time validator (`object_editor_unit_fields`) checks against, re-exported through
// `object_editor`. Referencing them here (never re-listing them) keeps persist-time and
// lowering-time validation from drifting apart.
use crate::object_editor::{
    ABILITY_KINDS, ABILITY_TARGET_TYPES, HERO_FLAGS, HERO_PRIMARY_ATTRS, WC3_ARMOR_TYPES,
    WC3_ATTACK_TYPES, WC3_MOVE_TYPES, WC3_TARGET_FLAGS,
};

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
        // #818 full WC3 unit field set: reject out-of-band numerics at persist time so a
        // poisoned stat can never reach the Aster vault (edge case: invalid -> nothing persisted).
        "stats.armor" => validate_u32_range(field, key, value, 0, 1_000),
        "art.scale_pct" => validate_u32_range(field, key, value, 1, 1_000),
        "combat.damage_dice" | "combat.damage_sides" => {
            validate_u32_range(field, key, value, 1, 100)
        }
        "combat.damage_base" => validate_u32_range(field, key, value, 0, 100_000),
        "combat.attack_cooldown_ms" => validate_u32_range(field, key, value, 1, 600_000),
        "combat.attack_range" | "movement.height" => {
            validate_u32_range(field, key, value, 0, 100_000)
        }
        "movement.turn_rate_pct" => validate_u32_range(field, key, value, 0, 100),
        "economy.gold_cost" | "economy.lumber_cost" => {
            validate_u32_range(field, key, value, 0, 1_000_000)
        }
        "economy.food_cost" => validate_u32_range(field, key, value, 0, 200),
        "economy.build_time_secs" => validate_u32_range(field, key, value, 0, 100_000),
        // #818 full WC3 unit field set: reject out-of-band ENUMS and FLAGS at persist time too,
        // against the SAME canonical sets the lowering-time validator uses, so a bogus
        // attack/armor/movement type or targeting flag can never reach the Aster vault and only
        // fail later at lowering (edge case: invalid -> nothing persisted).
        "combat.attack_type" => validate_enum_value(field, key, value, WC3_ATTACK_TYPES),
        "combat.armor_type" => validate_enum_value(field, key, value, WC3_ARMOR_TYPES),
        "movement.type" => validate_enum_value(field, key, value, WC3_MOVE_TYPES),
        "combat.targets_allowed" => validate_flag_list(field, key, value, WC3_TARGET_FLAGS),
        // #819 ability field set: reject out-of-band enums/flags/ranges at persist time against
        // the SAME canonical sets the lowering-time validator uses (single source of truth), so a
        // bogus ability can never reach the Aster vault and only fail later at lowering.
        "ability.kind" => validate_enum_value(field, key, value, ABILITY_KINDS),
        "ability.targeting" => validate_enum_value(field, key, value, ABILITY_TARGET_TYPES),
        "ability.targets_allowed" => validate_flag_list(field, key, value, WC3_TARGET_FLAGS),
        "ability.mana_cost" => validate_u32_range(field, key, value, 0, 1_000_000),
        "ability.cooldown_ms" | "ability.duration_ms" => {
            validate_u32_range(field, key, value, 0, 600_000)
        }
        "ability.cast_range" | "ability.area_of_effect" => {
            validate_u32_range(field, key, value, 0, 100_000)
        }
        "ability.levels" => validate_u32_range(field, key, value, 1, 100),
        "ability.scaling.base_damage"
        | "ability.scaling.mana_cost"
        | "ability.scaling.duration_ms"
        | "ability.scaling.area_of_effect" => validate_u32_list(field, key, value, 0, 1_000_000),
        "ability.effects" | "ability.requirements" => validate_id_list(field, key, value),
        // #820 hero field set: same single-source-of-truth persist-time rejection.
        "hero.primary_attribute" => validate_enum_value(field, key, value, HERO_PRIMARY_ATTRS),
        "hero.flags" => validate_flag_list(field, key, value, HERO_FLAGS),
        "hero.str_base" | "hero.agi_base" | "hero.int_base" => {
            validate_u32_range(field, key, value, 0, 1_000)
        }
        "hero.str_gain_milli"
        | "hero.agi_gain_milli"
        | "hero.int_gain_milli"
        | "hero.revive_base_time_secs"
        | "hero.revive_time_per_level_secs" => validate_u32_range(field, key, value, 0, 100_000),
        "hero.revive_base_cost_gold" | "hero.revive_cost_per_level_gold" => {
            validate_u32_range(field, key, value, 0, 1_000_000)
        }
        "hero.learnable" => validate_learnable_list(field, key, value),
        _ => Ok(()),
    }
}

fn validate_u32_list(
    field: &str,
    key: &str,
    value: &str,
    min: u32,
    max: u32,
) -> Result<(), EngineError> {
    for token in value
        .split([',', '|'])
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        validate_u32_range(field, key, token, min, max)?;
    }
    Ok(())
}

fn validate_id_list(field: &str, key: &str, value: &str) -> Result<(), EngineError> {
    let ids = value
        .split([',', '|'])
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .collect::<Vec<_>>();
    let mut seen = BTreeSet::new();
    for id in ids {
        validate_identifier(key, id)?;
        if !seen.insert(id) {
            return Err(invalid_mcp_object(
                format!("{field}.{key}"),
                format!("duplicate id {id}"),
            ));
        }
    }
    Ok(())
}

fn validate_learnable_list(field: &str, key: &str, value: &str) -> Result<(), EngineError> {
    let mut seen = BTreeSet::new();
    for token in value
        .split([',', '|'])
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        let (ability_id, level) = token.split_once('@').ok_or_else(|| {
            invalid_mcp_object(
                format!("{field}.{key}"),
                format!("slot {token} must be <ability_id>@<level>"),
            )
        })?;
        validate_identifier(key, ability_id.trim())?;
        validate_u32_range(field, key, level.trim(), 1, 100)?;
        if !seen.insert(ability_id.trim().to_string()) {
            return Err(invalid_mcp_object(
                format!("{field}.{key}"),
                format!("duplicate learnable ability {}", ability_id.trim()),
            ));
        }
    }
    Ok(())
}

fn validate_enum_value(
    field: &str,
    key: &str,
    value: &str,
    allowed: &[&str],
) -> Result<(), EngineError> {
    if !allowed.contains(&value.trim()) {
        return Err(invalid_mcp_object(
            format!("{field}.{key}"),
            format!("{value} is not one of {allowed:?}"),
        ));
    }
    Ok(())
}

fn validate_flag_list(
    field: &str,
    key: &str,
    value: &str,
    allowed: &[&str],
) -> Result<(), EngineError> {
    let flags = value
        .split([',', '|'])
        .map(str::trim)
        .filter(|flag| !flag.is_empty())
        .collect::<Vec<_>>();
    if flags.is_empty() {
        return Err(invalid_mcp_object(
            format!("{field}.{key}"),
            "at least one flag is required",
        ));
    }
    let mut seen = BTreeSet::new();
    for flag in flags {
        if !allowed.contains(&flag) {
            return Err(invalid_mcp_object(
                format!("{field}.{key}"),
                format!("{flag} is not one of {allowed:?}"),
            ));
        }
        if !seen.insert(flag) {
            return Err(invalid_mcp_object(
                format!("{field}.{key}"),
                format!("duplicate flag {flag}"),
            ));
        }
    }
    Ok(())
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
