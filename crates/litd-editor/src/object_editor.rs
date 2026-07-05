//! Object-editor unit lowering and runtime readback for copy/edit workflows.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use litd_engine::{
    EngineError,
    calyx_content::{
        EngineCalyxContentStore, EngineContentKind, EngineContentRecord, EngineContentSource,
    },
    calyx_lowering::{EngineLoweredSimPackage, EngineLoweredSimReadback, EngineLoweringValve},
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
    math::{Fixed, FixedVec3, Transform},
    sim::{FixedTickSim, SimConfig},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    history::{EditorDocument, EditorObject},
    mcp_object_tools::{
        APPLY_OBJECT_DELTA_TOOL, ObjectBaseTemplate, ObjectDataKind, ObjectPropertyDelta,
        call_mcp_object_tool, read_mcp_object_document,
    },
};

pub const OBJECT_EDITOR_UNIT_TOML_SCHEMA_VERSION: u32 = 1;
pub const OBJECT_EDITOR_LOWERING_VERSION: &str = "litd-editor.object_editor.v1";
pub const UNIT_MOVE_SPEED_MIN: u32 = 1;
pub const UNIT_MOVE_SPEED_MAX: u32 = 522;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectEditorLoweredUnitDocument {
    pub schema_version: u32,
    pub lowering_fingerprint: String,
    pub unit: ObjectEditorLoweredUnit,
    pub validation: ObjectEditorLoweringValidation,
    pub provenance: ObjectEditorLoweringProvenance,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectEditorLoweredUnit {
    pub object_id: String,
    pub rawcode: String,
    pub base_object_id: String,
    pub display_name: String,
    pub hit_points: u32,
    pub move_speed: u32,
    pub model: String,
    pub abilities: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectEditorLoweringValidation {
    pub lower_unit_valid: bool,
    pub range_checked: bool,
    pub ability_count: usize,
    pub field_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectEditorLoweringProvenance {
    pub source_document_id: String,
    pub source_revision_id: String,
    pub source_object_id: String,
    pub lowering_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectEditorLoweredUnitToml {
    pub canonical_toml: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectEditorFieldValidation {
    pub field: String,
    pub value: String,
    pub valid: bool,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectEditorLiveValidation {
    pub object_id: String,
    pub valid: bool,
    pub fields: Vec<ObjectEditorFieldValidation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectEditorTomlReadback {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub fingerprint: String,
    pub document: ObjectEditorLoweredUnitDocument,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObjectEditorSimReadback {
    pub runtime_vault_dir: String,
    pub unit_object_id: String,
    pub move_speed: u32,
    pub move_speed_fp: i64,
    pub abilities: Vec<String>,
    pub content_cx_id: String,
    pub content_input_sha256: String,
    pub lowered_package: EngineLoweredSimPackage,
    pub lowered_readback: EngineLoweredSimReadback,
    pub sim_body_id: u32,
    pub sim_body_count: usize,
    pub sim_velocity_x_raw: i64,
    pub sim_state_hash: u64,
}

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
            field_count: 7,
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

fn lowered_unit_from_object(object: &EditorObject) -> Result<ObjectEditorLoweredUnit, EngineError> {
    Ok(ObjectEditorLoweredUnit {
        object_id: object.id.clone(),
        rawcode: required_property(object, "object.rawcode")?,
        base_object_id: required_property(object, "object.base_id")?,
        display_name: required_property(object, "object.display_name")?,
        hit_points: parse_u32_property(object, "stats.hit_points", 1, 1_000_000)?,
        move_speed: parse_u32_property(
            object,
            "stats.move_speed",
            UNIT_MOVE_SPEED_MIN,
            UNIT_MOVE_SPEED_MAX,
        )?,
        model: required_property(object, "art.model")?,
        abilities: ability_list(
            object
                .properties
                .get("abilities.normal")
                .map(String::as_str),
        )?,
    })
}

fn validate_lowered_unit_document(
    document: &ObjectEditorLoweredUnitDocument,
) -> Result<(), EngineError> {
    if document.schema_version != OBJECT_EDITOR_UNIT_TOML_SCHEMA_VERSION {
        return invalid_object_editor("toml.schema_version", "expected schema version 1");
    }
    if document.lowering_fingerprint.trim().is_empty()
        || document.unit.object_id.trim().is_empty()
        || document.unit.rawcode.len() != 4
        || document.unit.base_object_id.trim().is_empty()
        || document.unit.display_name.trim().is_empty()
        || document.unit.model.trim().is_empty()
        || !document.validation.lower_unit_valid
        || !document.validation.range_checked
        || document.provenance.lowering_version != OBJECT_EDITOR_LOWERING_VERSION
    {
        return invalid_object_editor(
            "toml.required",
            "lowered unit TOML is missing required data",
        );
    }
    validate_range(
        "toml.unit.move_speed",
        document.unit.move_speed,
        UNIT_MOVE_SPEED_MIN,
        UNIT_MOVE_SPEED_MAX,
    )?;
    validate_range(
        "toml.unit.hit_points",
        document.unit.hit_points,
        1,
        1_000_000,
    )?;
    validate_ability_uniqueness(&document.unit.abilities)?;
    Ok(())
}

fn lowered_unit_fingerprint(
    document: &ObjectEditorLoweredUnitDocument,
) -> Result<String, EngineError> {
    let mut preimage = document.clone();
    preimage.lowering_fingerprint.clear();
    let text = toml::to_string(&preimage).map_err(|error| EngineError::SerializationFailed {
        format: "toml",
        reason: format!("encode lowered unit fingerprint preimage failed: {error}"),
    })?;
    Ok(litd_hash::fnv1a64_hex(text.as_bytes()))
}

fn object_data_kind(kind: &str) -> Option<ObjectDataKind> {
    Some(match kind {
        "Unit" => ObjectDataKind::Unit,
        "Hero" => ObjectDataKind::Hero,
        "Ability" => ObjectDataKind::Ability,
        "Item" => ObjectDataKind::Item,
        "Buff" => ObjectDataKind::Buff,
        "Upgrade" => ObjectDataKind::Upgrade,
        _ => return None,
    })
}

fn editable_properties(object: &EditorObject) -> BTreeMap<String, String> {
    object
        .properties
        .iter()
        .filter(|(key, _)| !key.starts_with("object."))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

fn required_property(object: &EditorObject, key: &str) -> Result<String, EngineError> {
    object
        .properties
        .get(key)
        .filter(|value| !value.trim().is_empty())
        .cloned()
        .ok_or_else(|| object_editor_error(key, "required unit property is missing"))
}

fn parse_u32_property(
    object: &EditorObject,
    key: &str,
    min: u32,
    max: u32,
) -> Result<u32, EngineError> {
    let value = required_property(object, key)?;
    let parsed = value
        .parse::<u32>()
        .map_err(|_| object_editor_error(key, format!("must be an integer in {min}..={max}")))?;
    validate_range(key, parsed, min, max)?;
    Ok(parsed)
}

fn validate_range(field: &str, value: u32, min: u32, max: u32) -> Result<(), EngineError> {
    if value < min || value > max {
        return invalid_object_editor(field, format!("must be in {min}..={max}; got {value}"));
    }
    Ok(())
}

fn ability_list(value: Option<&str>) -> Result<Vec<String>, EngineError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let abilities = value
        .split([',', '|'])
        .map(str::trim)
        .filter(|ability| !ability.is_empty())
        .map(str::to_string)
        .collect::<Vec<_>>();
    validate_ability_uniqueness(&abilities)?;
    Ok(abilities)
}

fn validate_ability_uniqueness(abilities: &[String]) -> Result<(), EngineError> {
    let mut unique = BTreeSet::new();
    for ability in abilities {
        if ability.trim().is_empty() {
            return invalid_object_editor("unit.abilities", "ability id must be non-empty");
        }
        if !unique.insert(ability.as_str()) {
            return invalid_object_editor(
                "unit.abilities",
                format!("duplicate ability id {ability}"),
            );
        }
    }
    Ok(())
}

fn push_required(
    fields: &mut Vec<ObjectEditorFieldValidation>,
    field: &str,
    value: &str,
    valid: bool,
) {
    fields.push(ObjectEditorFieldValidation {
        field: field.to_string(),
        value: value.to_string(),
        valid,
        message: if valid {
            "ok".to_string()
        } else {
            "required value failed LowerUnit validation".to_string()
        },
    });
}

fn push_required_property(
    fields: &mut Vec<ObjectEditorFieldValidation>,
    object: &EditorObject,
    key: &str,
) {
    let value = object.properties.get(key).cloned().unwrap_or_default();
    push_required(fields, key, &value, !value.trim().is_empty());
}

fn push_u32_property(
    fields: &mut Vec<ObjectEditorFieldValidation>,
    object: &EditorObject,
    key: &str,
    min: u32,
    max: u32,
) {
    let value = object.properties.get(key).cloned().unwrap_or_default();
    let valid = value
        .parse::<u32>()
        .map(|parsed| parsed >= min && parsed <= max)
        .unwrap_or(false);
    fields.push(ObjectEditorFieldValidation {
        field: key.to_string(),
        value,
        valid,
        message: if valid {
            format!("ok {min}..={max}")
        } else {
            format!("must be an integer in {min}..={max}")
        },
    });
}

fn push_model_property(
    fields: &mut Vec<ObjectEditorFieldValidation>,
    object: &EditorObject,
    key: &str,
) {
    let value = object.properties.get(key).cloned().unwrap_or_default();
    let lower = value.to_ascii_lowercase();
    let valid = lower.ends_with(".mdl") || lower.ends_with(".glb") || lower.ends_with(".gltf");
    fields.push(ObjectEditorFieldValidation {
        field: key.to_string(),
        value,
        valid,
        message: if valid {
            "ok".to_string()
        } else {
            "model path must end in .mdl, .glb, or .gltf".to_string()
        },
    });
}

fn push_abilities_property(
    fields: &mut Vec<ObjectEditorFieldValidation>,
    object: &EditorObject,
    key: &str,
) {
    let value = object.properties.get(key).cloned().unwrap_or_default();
    let valid = ability_list(Some(&value)).is_ok();
    fields.push(ObjectEditorFieldValidation {
        field: key.to_string(),
        value,
        valid,
        message: if valid {
            "ok".to_string()
        } else {
            "ability ids must be non-empty and unique".to_string()
        },
    });
}

fn invalid_object_editor<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(object_editor_error(field, reason))
}

fn object_editor_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.object_editor.{}", field.into()),
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "object_editor_tests.rs"]
mod tests;
