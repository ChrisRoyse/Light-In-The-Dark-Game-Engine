//! Object-editor unit lowering and runtime readback for copy/edit workflows.

use std::{collections::BTreeMap, fs, path::Path};

use litd_engine::{
    EngineError,
    calyx_content::{
        EngineCalyxContentStore, EngineContentKind, EngineContentRecord, EngineContentSource,
    },
    calyx_lowering::EngineLoweringValve,
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
    math::{Fixed, FixedVec3, Transform},
    sim::{FixedTickSim, SimConfig},
};
use serde_json::json;

use crate::{
    history::{EditorDocument, EditorObject},
    mcp_object_tools::{
        APPLY_OBJECT_DELTA_TOOL, ObjectBaseTemplate, ObjectPropertyDelta, call_mcp_object_tool,
        read_mcp_object_document,
    },
};

#[path = "object_editor_ability.rs"]
mod ability;
#[path = "object_editor_ability_fields.rs"]
mod ability_fields;
#[path = "object_editor_document.rs"]
mod document;
#[path = "object_editor_field_extract.rs"]
mod field_extract;
#[path = "object_editor_field_helpers.rs"]
mod field_helpers;
#[path = "object_editor_hero.rs"]
mod hero;
#[path = "object_editor_hero_fields.rs"]
mod hero_fields;
#[path = "object_editor_item.rs"]
mod item;
#[path = "object_editor_item_fields.rs"]
mod item_fields;
#[path = "object_editor_shop.rs"]
mod shop;
#[path = "object_editor_shop_fields.rs"]
mod shop_fields;
#[path = "object_editor_unit_fields.rs"]
mod unit_fields;
#[path = "object_editor_validation.rs"]
mod validation;
// #825 tech-tree requirement records + #827 gameplay constants, each a typed field-set module
// paired with a #829-valve lowering module, mirroring the #818 unit split above.
#[path = "object_editor_constants_fields.rs"]
mod constants_fields;
#[path = "object_editor_constants_lowering.rs"]
mod constants_lowering;
#[path = "object_editor_tech_fields.rs"]
mod tech_fields;
#[path = "object_editor_tech_lowering.rs"]
mod tech_lowering;

// #1466: data model + version constants live in `document`; validation/property/lowering helpers
// live in `validation`. Re-export the data model so every existing `object_editor::ObjectEditor*`
// path is unchanged; bring the crate-private helpers into scope so the public API below calls them
// by name exactly as before.
pub use ability::*;
pub use ability_fields::{
    ABILITY_KINDS, ABILITY_PROPERTY_KEYS, ABILITY_TARGET_TYPES, AbilityFields, AbilityScaling,
};
pub use document::*;
pub use hero::*;
pub use hero_fields::{
    HERO_FLAGS, HERO_PRIMARY_ATTRS, HERO_PROPERTY_KEYS, HeroFields, HeroLearnableSlot,
};
// #821 item authoring surface + #822 commerce (recipe/shop/drop-table) authoring surface,
// re-exported so `crate::object_editor::*` paths mirror the #818 unit surface. The enum/flag/
// range constant sets are the SINGLE SOURCE consumed by BOTH persist-time validation
// (`mcp_object_tools_validation`) and lowering-time validation.
pub use item::*;
pub use item_fields::{
    ITEM_BONUS_ARMOR_MAX, ITEM_BONUS_ATTACK_MAX, ITEM_BONUS_ATTR_MAX, ITEM_BONUS_HP_MAX,
    ITEM_BONUS_MANA_MAX, ITEM_CHARGES_MAX, ITEM_CLASSES, ITEM_COST_MAX, ITEM_DROP_ON_DEATH,
    ITEM_INTERVAL_MAX, ITEM_INVENTORY_FLAGS, ITEM_PICKUP_RANGE_MAX, ITEM_PROPERTY_KEYS,
    ITEM_STOCK_MAX, ItemAbilities, ItemArt, ItemBonuses, ItemCharges, ItemClassification,
    ItemEconomy, ItemPickupDrop, ItemStock, ItemWc3Fields,
};
pub use shop::*;
pub use shop_fields::{
    COMMERCE_KINDS, COMMERCE_PROPERTY_KEYS, CommerceRecord, DROP_MAX_ENTRIES, DROP_WEIGHT_MAX,
    DROP_WEIGHT_SUM_MAX, DropEntry, DropTableRecord, RECIPE_MAX_COMPONENTS, RecipeRecord,
    SHOP_INTERVAL_MAX, SHOP_MAX_STOCK_ITEMS, SHOP_STOCK_MAX, ShopRecord,
};
use validation::*;
// Re-export the tech + constants field/lowering surfaces so callers reach them at
// `crate::object_editor::*` exactly like the unit surface.
pub use constants_fields::{
    CONVERSION_RATE_MAX, CYCLE_LEN_MAX, CYCLE_LEN_MIN, DROP_RATE_PCT_MAX, FOOD_CAP_MAX,
    GAMEPLAY_CONSTANT_PROPERTY_KEYS, HERO_LEVEL_MAX, LoweredGameplayConstants, REVIVE_GOLD_MAX,
    REVIVE_SECS_MAX, XP_GAIN_BASE_MAX, XP_GAIN_PCT_MAX, XP_MAX_LEVELS, XP_THRESHOLD_MAX,
    gameplay_constants_base_properties,
};
pub use constants_lowering::{
    ObjectEditorConstantsReadback, ObjectEditorLoweredConstantsDocument,
    ObjectEditorLoweredConstantsToml, lower_constants_from_document,
    lower_constants_from_document_path, read_lowered_constants_toml, verify_lowered_constants_toml,
    write_lowered_constants_toml,
};
pub use tech_fields::{
    LoweredTechTree, TECH_MAX_EQUIVALENTS, TECH_MAX_REQUIRES, TECH_PROPERTY_KEYS, TECH_TIER_MAX,
    TechRequirementRecord,
};
pub use tech_lowering::{
    ObjectEditorLoweredTechDocument, ObjectEditorLoweredTechToml, ObjectEditorTechReadback,
    lower_tech_from_document, lower_tech_from_document_path, read_lowered_tech_toml,
    verify_lowered_tech_toml, write_lowered_tech_toml,
};

pub fn issue732_base_document() -> EditorDocument {
    let mut document = EditorDocument::new(
        "calyx://world/issue732-object-editor",
        "issue732-object-editor-rev-1",
    )
    .expect("issue732 base document must validate");
    document
        .upsert_object(
            EditorObject::new("base.unit.footman", "Unit", None, Transform::IDENTITY)
                .with_property("object.rawcode", "uFtm")
                .with_property("object.display_name", "Footman")
                .with_property("stats.hit_points", "420")
                .with_property("stats.move_speed", "270")
                .with_property("art.model", "units/human/Footman/Footman.mdl")
                .with_property("abilities.normal", "ability.issue732.defend"),
        )
        .expect("issue732 base unit must validate");
    document
        .upsert_object(
            EditorObject::new(
                "ability.issue732.defend",
                "Ability",
                None,
                Transform::IDENTITY,
            )
            .with_property("object.rawcode", "Adef")
            .with_property("object.display_name", "Defend")
            .with_property("ability.mana_cost", "0"),
        )
        .expect("issue732 defend ability must validate");
    document
        .upsert_object(
            EditorObject::new(
                "ability.issue732.guardian_leap",
                "Ability",
                None,
                Transform::IDENTITY,
            )
            .with_property("object.rawcode", "Aglp")
            .with_property("object.display_name", "Guardian Leap")
            .with_property("ability.mana_cost", "35"),
        )
        .expect("issue732 leap ability must validate");
    document
}

pub fn object_editor_base_templates(
    document: &EditorDocument,
) -> Result<Vec<ObjectBaseTemplate>, EngineError> {
    let mut templates = document
        .objects
        .values()
        .filter_map(|object| {
            object_data_kind(&object.kind).map(|kind| ObjectBaseTemplate {
                base_object_id: object.id.clone(),
                kind,
                display_name: object
                    .properties
                    .get("object.display_name")
                    .cloned()
                    .unwrap_or_else(|| object.id.clone()),
                properties: editable_properties(object),
            })
        })
        .collect::<Vec<_>>();
    templates.sort_by(|left, right| left.base_object_id.cmp(&right.base_object_id));
    if templates.is_empty() {
        return invalid_object_editor("base_templates", "no supported base objects found");
    }
    Ok(templates)
}

pub fn lower_unit_from_object(
    document: &EditorDocument,
    object_id: &str,
) -> Result<ObjectEditorLoweredUnitToml, EngineError> {
    let object = document.objects.get(object_id).ok_or_else(|| {
        object_editor_error("unit.object_id", format!("missing object {object_id}"))
    })?;
    let validation = validate_unit_object_for_lowering(object);
    if !validation.valid {
        let first = validation
            .fields
            .iter()
            .find(|field| !field.valid)
            .map(|field| format!("{}: {}", field.field, field.message))
            .unwrap_or_else(|| "unit failed LowerUnit validation".to_string());
        return invalid_object_editor("unit.lower", first);
    }
    let unit = lowered_unit_from_object(object)?;
    let mut document = ObjectEditorLoweredUnitDocument {
        schema_version: OBJECT_EDITOR_UNIT_TOML_SCHEMA_VERSION,
        lowering_fingerprint: String::new(),
        validation: ObjectEditorLoweringValidation {
            lower_unit_valid: true,
            range_checked: true,
            ability_count: unit.abilities.len(),
            field_count: 7 + WC3_UNIT_PROPERTY_KEYS.len(),
        },
        provenance: ObjectEditorLoweringProvenance {
            source_document_id: document.calyx_document_id.clone(),
            source_revision_id: document.revision_id.clone(),
            source_object_id: object_id.to_string(),
            lowering_version: OBJECT_EDITOR_LOWERING_VERSION.to_string(),
        },
        unit,
    };
    document.lowering_fingerprint = lowered_unit_fingerprint(&document)?;
    let canonical_toml =
        toml::to_string(&document).map_err(|error| EngineError::SerializationFailed {
            format: "toml",
            reason: format!("encode lowered object-editor unit TOML failed: {error}"),
        })?;
    Ok(ObjectEditorLoweredUnitToml {
        canonical_toml,
        fingerprint: document.lowering_fingerprint,
    })
}

pub fn lower_unit_from_document_path(
    document_path: impl AsRef<Path>,
    object_id: &str,
) -> Result<ObjectEditorLoweredUnitToml, EngineError> {
    let readback = read_mcp_object_document(document_path)?;
    lower_unit_from_object(&readback.document, object_id)
}

pub fn verify_lowered_unit_toml(
    canonical_toml: &str,
    expected_fingerprint: &str,
) -> Result<ObjectEditorLoweredUnitDocument, EngineError> {
    if expected_fingerprint.trim().is_empty() {
        return invalid_object_editor("toml.fingerprint", "expected fingerprint must be non-empty");
    }
    let document: ObjectEditorLoweredUnitDocument =
        toml::from_str(canonical_toml).map_err(|error| EngineError::SerializationFailed {
            format: "toml",
            reason: format!("parse lowered object-editor unit TOML failed: {error}"),
        })?;
    validate_lowered_unit_document(&document)?;
    if document.lowering_fingerprint != expected_fingerprint {
        return Err(EngineError::SerializedFingerprintMismatch {
            expected: expected_fingerprint.to_string(),
            actual: document.lowering_fingerprint,
        });
    }
    let actual = lowered_unit_fingerprint(&document)?;
    if actual != expected_fingerprint {
        return Err(EngineError::SerializedFingerprintMismatch {
            expected: expected_fingerprint.to_string(),
            actual,
        });
    }
    Ok(document)
}

pub fn write_lowered_unit_toml(
    path: impl AsRef<Path>,
    artifact: &ObjectEditorLoweredUnitToml,
) -> Result<ObjectEditorTomlReadback, EngineError> {
    let path = path.as_ref();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            object_editor_error(
                "toml.parent",
                format!("create {}: {error}", parent.display()),
            )
        })?;
    }
    fs::write(path, artifact.canonical_toml.as_bytes()).map_err(|error| {
        object_editor_error("toml.write", format!("write {}: {error}", path.display()))
    })?;
    read_lowered_unit_toml(path, &artifact.fingerprint)
}

pub fn read_lowered_unit_toml(
    path: impl AsRef<Path>,
    expected_fingerprint: &str,
) -> Result<ObjectEditorTomlReadback, EngineError> {
    let path = path.as_ref();
    let bytes = fs::read(path).map_err(|error| {
        object_editor_error("toml.read", format!("read {}: {error}", path.display()))
    })?;
    let text = String::from_utf8(bytes.clone()).map_err(|error| {
        object_editor_error(
            "toml.utf8",
            format!("{} is not UTF-8: {error}", path.display()),
        )
    })?;
    let document = verify_lowered_unit_toml(&text, expected_fingerprint)?;
    Ok(ObjectEditorTomlReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: litd_hash::sha256_hex(&bytes),
        fingerprint: expected_fingerprint.to_string(),
        document,
    })
}

pub fn revert_unit_from_toml(
    document_path: impl AsRef<Path>,
    ledger_path: impl AsRef<Path>,
    ledger_id: &str,
    request_id: &str,
    requested_by: &str,
    canonical_toml: &str,
    expected_fingerprint: &str,
) -> Result<crate::mcp_object_tools::McpObjectToolCallOutput, EngineError> {
    let lowered = verify_lowered_unit_toml(canonical_toml, expected_fingerprint)?;
    let mut upsert_properties = BTreeMap::new();
    upsert_properties.insert(
        "stats.hit_points".to_string(),
        lowered.unit.hit_points.to_string(),
    );
    upsert_properties.insert(
        "stats.move_speed".to_string(),
        lowered.unit.move_speed.to_string(),
    );
    upsert_properties.insert("art.model".to_string(), lowered.unit.model.clone());
    let mut remove_properties = Vec::new();
    if lowered.unit.abilities.is_empty() {
        remove_properties.push("abilities.normal".to_string());
    } else {
        upsert_properties.insert(
            "abilities.normal".to_string(),
            lowered.unit.abilities.join(","),
        );
    }
    call_mcp_object_tool(
        APPLY_OBJECT_DELTA_TOOL,
        json!({
            "document_path": document_path.as_ref(),
            "ledger_path": ledger_path.as_ref(),
            "ledger_id": ledger_id,
            "request_id": request_id,
            "requested_by": requested_by,
            "initial_document": null,
            "object_id": lowered.unit.object_id,
            "delta": ObjectPropertyDelta {
                set_kind: None,
                upsert_properties,
                remove_properties,
            }
        }),
    )
}

pub fn load_lowered_unit_toml_into_sim(
    canonical_toml: &str,
    expected_fingerprint: &str,
    runtime_vault_dir: impl AsRef<Path>,
) -> Result<ObjectEditorSimReadback, EngineError> {
    let lowered = verify_lowered_unit_toml(canonical_toml, expected_fingerprint)?;
    let runtime_vault_dir = runtime_vault_dir.as_ref();
    let db = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(runtime_vault_dir))
        .map_err(|error| object_editor_error("runtime.db", error.to_string()))?;
    let store = EngineCalyxContentStore::new(db);
    let move_speed_fp = Fixed::from_i32(lowered.unit.move_speed as i32).raw();
    let content = store
        .put_content(&EngineContentRecord {
            kind: EngineContentKind::Unit,
            id: lowered.unit.object_id.clone(),
            display_name: lowered.unit.display_name.clone(),
            payload: json!({
                "unit_id": lowered.unit.object_id,
                "rawcode": lowered.unit.rawcode,
                "hit_points": lowered.unit.hit_points,
                "move_speed": lowered.unit.move_speed,
                "move_speed_fp": move_speed_fp,
                "model": lowered.unit.model,
                "abilities": lowered.unit.abilities,
            }),
            source: EngineContentSource {
                path: format!("object-editor://lowered-unit/{}", lowered.unit.object_id),
                author: lowered.provenance.lowering_version.clone(),
                source_hash: expected_fingerprint.to_string(),
            },
            anchors: Vec::new(),
        })
        .map_err(|error| object_editor_error("runtime.content", error.to_string()))?;
    let package = EngineLoweringValve::lower_content_for_sim(&content)
        .map_err(|error| object_editor_error("runtime.lower", error.to_string()))?;
    let lowered_readback = EngineLoweringValve::verify_lowered_package(&package)
        .map_err(|error| object_editor_error("runtime.verify", error.to_string()))?;
    let mut sim = FixedTickSim::<4>::new(SimConfig::new(64)?, 732)?;
    let body = sim.spawn_body(
        FixedVec3::ZERO,
        FixedVec3::new(
            Fixed::from_i32(lowered.unit.move_speed as i32),
            Fixed::ZERO,
            Fixed::ZERO,
        ),
        FixedVec3::ZERO,
    )?;
    let body_state = sim.body_state(body).ok_or_else(|| {
        object_editor_error("runtime.sim_body", "spawned unit body missing from sim")
    })?;
    Ok(ObjectEditorSimReadback {
        runtime_vault_dir: runtime_vault_dir.display().to_string(),
        unit_object_id: lowered.unit.object_id,
        move_speed: lowered.unit.move_speed,
        move_speed_fp,
        abilities: lowered.unit.abilities,
        content_cx_id: content.cx_id,
        content_input_sha256: content.input_sha256,
        lowered_package: package,
        lowered_readback,
        sim_body_id: body.index(),
        sim_body_count: sim.body_count(),
        sim_velocity_x_raw: body_state.velocity.x.raw(),
        sim_state_hash: sim.state_hash(),
    })
}

pub fn validate_unit_object_for_lowering(object: &EditorObject) -> ObjectEditorLiveValidation {
    let mut fields = Vec::new();
    push_required(
        &mut fields,
        "object.kind",
        &object.kind,
        object.kind == "Unit",
    );
    push_required_property(&mut fields, object, "object.rawcode");
    push_required_property(&mut fields, object, "object.display_name");
    push_u32_property(&mut fields, object, "stats.hit_points", 1, 1_000_000);
    push_u32_property(
        &mut fields,
        object,
        "stats.move_speed",
        UNIT_MOVE_SPEED_MIN,
        UNIT_MOVE_SPEED_MAX,
    );
    push_model_property(&mut fields, object, "art.model");
    push_abilities_property(&mut fields, object, "abilities.normal");
    let valid = fields.iter().all(|field| field.valid);
    ObjectEditorLiveValidation {
        object_id: object.id.clone(),
        valid,
        fields,
    }
}

#[cfg(test)]
#[path = "object_editor_tests.rs"]
mod tests;
