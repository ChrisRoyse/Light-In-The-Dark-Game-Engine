use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Result,
    structured_schema::{StructuredFieldSchema, StructuredFieldTag},
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub enum StructuredFieldLensMetadata {
    None,
    Categorical {
        buckets: &'static [&'static str],
    },
    Ordinal {
        levels: &'static [&'static str],
    },
    Set {
        fields: &'static [&'static str],
        vocabulary: &'static [&'static str],
        separator: &'static str,
    },
}

impl StructuredFieldLensMetadata {
    pub const fn is_none(self) -> bool {
        matches!(self, Self::None)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct StructuredRecordVectorFieldSchema {
    pub field: &'static str,
    pub offset: f64,
    pub scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct StructuredReferenceGraphEdgeSchema {
    pub src: &'static str,
    pub dst: &'static str,
    pub weight: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub enum StructuredEntityLensMetadata {
    Field {
        field: &'static str,
        metadata: StructuredFieldLensMetadata,
    },
    RecordVector {
        name: &'static str,
        fields: &'static [StructuredRecordVectorFieldSchema],
    },
    ReferenceGraph {
        name: &'static str,
        entity_field: &'static str,
        relation_fields: &'static [&'static str],
        edges: &'static [StructuredReferenceGraphEdgeSchema],
    },
}

pub fn entity_lens_metadata(
    domain: &str,
    entity_type: &str,
) -> &'static [StructuredEntityLensMetadata] {
    match (domain, entity_type) {
        ("object", "game_object") => OBJECT_GAME_OBJECT_METADATA,
        ("players_economy", "player_economy") => PLAYER_ECONOMY_METADATA,
        _ => &[],
    }
}

pub fn validate_field_lens_metadata(metadata: StructuredFieldLensMetadata) -> Result<()> {
    match metadata {
        StructuredFieldLensMetadata::None => Ok(()),
        StructuredFieldLensMetadata::Categorical { buckets } => {
            validate_string_set("categorical bucket", buckets, 1, false)
        }
        StructuredFieldLensMetadata::Ordinal { levels } => {
            validate_string_set("ordinal level", levels, 2, true)
        }
        StructuredFieldLensMetadata::Set {
            fields,
            vocabulary,
            separator,
        } => {
            validate_string_set("set source field", fields, 1, true)?;
            validate_string_set("set vocabulary token", vocabulary, 1, true)?;
            if separator.is_empty() {
                return Err(schema_error("set metadata separator must be non-empty"));
            }
            Ok(())
        }
    }
}

pub fn validate_field_lens_metadata_for_tag(
    field: &str,
    tag: StructuredFieldTag,
    metadata: StructuredFieldLensMetadata,
) -> Result<()> {
    validate_field_lens_metadata(metadata)?;
    match metadata {
        StructuredFieldLensMetadata::None => Ok(()),
        StructuredFieldLensMetadata::Categorical { .. }
            if tag == StructuredFieldTag::Categorical =>
        {
            Ok(())
        }
        StructuredFieldLensMetadata::Ordinal { .. } if tag == StructuredFieldTag::Ordinal => Ok(()),
        StructuredFieldLensMetadata::Set { .. } if tag == StructuredFieldTag::Set => Ok(()),
        _ => Err(schema_error(format!(
            "structured field {field} tag {} does not match frozen lens metadata",
            tag.as_str()
        ))),
    }
}

pub fn validate_entity_lens_metadata(
    entity_type: &str,
    fields: &[StructuredFieldSchema],
    metadata: &[StructuredEntityLensMetadata],
) -> Result<()> {
    let field_names = fields
        .iter()
        .map(|field| field.name)
        .collect::<BTreeSet<_>>();
    let field_tags = fields
        .iter()
        .map(|field| (field.name, field.tag))
        .collect::<BTreeMap<_, _>>();
    let mut field_metadata = BTreeSet::new();
    let mut lens_names = BTreeSet::new();
    for item in metadata {
        match item {
            StructuredEntityLensMetadata::Field { field, metadata } => {
                require_field(entity_type, &field_names, field)?;
                validate_field_lens_metadata_for_tag(
                    field,
                    *field_tags.get(field).expect("field was required above"),
                    *metadata,
                )?;
                if !field_metadata.insert(*field) {
                    return Err(schema_error(format!(
                        "structured entity {entity_type} has duplicate metadata for field {field}"
                    )));
                }
            }
            StructuredEntityLensMetadata::RecordVector { name, fields } => {
                validate_metadata_name("record vector name", name)?;
                if !lens_names.insert(*name) {
                    return Err(schema_error(format!(
                        "structured entity {entity_type} has duplicate lens metadata {name}"
                    )));
                }
                validate_record_vector_fields(entity_type, &field_names, fields)?;
            }
            StructuredEntityLensMetadata::ReferenceGraph {
                name,
                entity_field,
                relation_fields,
                edges,
            } => {
                validate_metadata_name("reference graph name", name)?;
                if !lens_names.insert(*name) {
                    return Err(schema_error(format!(
                        "structured entity {entity_type} has duplicate lens metadata {name}"
                    )));
                }
                require_field(entity_type, &field_names, entity_field)?;
                validate_string_set("reference graph relation field", relation_fields, 1, true)?;
                for field in *relation_fields {
                    require_field(entity_type, &field_names, field)?;
                }
                validate_reference_edges(edges)?;
            }
        }
    }
    Ok(())
}

pub fn lens_metadata_manifest(metadata: &[StructuredEntityLensMetadata]) -> String {
    metadata
        .iter()
        .map(|item| match item {
            StructuredEntityLensMetadata::Field { field, metadata } => {
                format!("field:{field}:{}", field_metadata_manifest(*metadata))
            }
            StructuredEntityLensMetadata::RecordVector { name, fields } => format!(
                "record_vector:{name}:{}",
                fields
                    .iter()
                    .map(|field| format!("{}:{:e}:{:e}", field.field, field.offset, field.scale))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            StructuredEntityLensMetadata::ReferenceGraph {
                name,
                entity_field,
                relation_fields,
                edges,
            } => format!(
                "reference_graph:{name}:{entity_field}:{}:{}",
                relation_fields.join(","),
                edges
                    .iter()
                    .map(|edge| format!("{}>{}:{:e}", edge.src, edge.dst, edge.weight))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        })
        .collect::<Vec<_>>()
        .join(";")
}

pub fn field_metadata_manifest(metadata: StructuredFieldLensMetadata) -> String {
    match metadata {
        StructuredFieldLensMetadata::None => "none".to_string(),
        StructuredFieldLensMetadata::Categorical { buckets } => {
            format!("categorical:{}", buckets.join(","))
        }
        StructuredFieldLensMetadata::Ordinal { levels } => format!("ordinal:{}", levels.join(",")),
        StructuredFieldLensMetadata::Set {
            fields,
            vocabulary,
            separator,
        } => format!(
            "set:{}:{}:{}",
            fields.join(","),
            vocabulary.join(","),
            separator
        ),
    }
}

fn validate_record_vector_fields(
    entity_type: &str,
    field_names: &BTreeSet<&'static str>,
    fields: &[StructuredRecordVectorFieldSchema],
) -> Result<()> {
    if fields.is_empty() {
        return Err(schema_error(
            "record vector metadata requires at least one field",
        ));
    }
    let mut seen = BTreeSet::new();
    for field in fields {
        require_field(entity_type, field_names, field.field)?;
        if !seen.insert(field.field) {
            return Err(schema_error(format!(
                "record vector metadata field {} is duplicated",
                field.field
            )));
        }
        if !field.offset.is_finite() || !field.scale.is_finite() || field.scale == 0.0 {
            return Err(schema_error(format!(
                "record vector metadata field {} has invalid offset/scale",
                field.field
            )));
        }
    }
    Ok(())
}

fn validate_reference_edges(edges: &[StructuredReferenceGraphEdgeSchema]) -> Result<()> {
    if edges.is_empty() {
        return Err(schema_error(
            "reference graph metadata requires at least one edge",
        ));
    }
    for edge in edges {
        validate_metadata_name("reference graph edge source", edge.src)?;
        validate_metadata_name("reference graph edge target", edge.dst)?;
        if !edge.weight.is_finite() || !(0.0..=1.0).contains(&edge.weight) {
            return Err(schema_error(format!(
                "reference graph metadata edge {}->{} has invalid weight",
                edge.src, edge.dst
            )));
        }
    }
    Ok(())
}

fn require_field(
    entity_type: &str,
    field_names: &BTreeSet<&'static str>,
    field: &str,
) -> Result<()> {
    validate_metadata_name("metadata field", field)?;
    if !field_names.contains(field) {
        return Err(schema_error(format!(
            "structured entity {entity_type} metadata references missing field {field}"
        )));
    }
    Ok(())
}

fn validate_string_set(
    kind: &str,
    values: &[&'static str],
    min_len: usize,
    reject_duplicates: bool,
) -> Result<()> {
    if values.len() < min_len {
        return Err(schema_error(format!("{kind} metadata has too few values")));
    }
    let mut seen = BTreeSet::new();
    for value in values {
        validate_metadata_name(kind, value)?;
        if reject_duplicates && !seen.insert(*value) {
            return Err(schema_error(format!(
                "{kind} metadata value {value} is duplicated"
            )));
        }
    }
    Ok(())
}

fn validate_metadata_name(kind: &str, value: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(schema_error(format!("{kind} must be non-empty")));
    }
    Ok(())
}

fn schema_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "repair frozen structured lens metadata before constructing exact structured panels",
    }
}

const OBJECT_GAME_OBJECT_METADATA: &[StructuredEntityLensMetadata] = &[
    StructuredEntityLensMetadata::Field {
        field: "kind",
        metadata: StructuredFieldLensMetadata::Categorical {
            buckets: &["unit", "item", "ability", "upgrade"],
        },
    },
    StructuredEntityLensMetadata::Field {
        field: "tech_tree_refs",
        metadata: StructuredFieldLensMetadata::Set {
            fields: &["tech_tree_refs"],
            vocabulary: &[
                "alchemy_lab",
                "arcane_sanctum",
                "barracks",
                "field_medicine",
                "keep",
            ],
            separator: "|",
        },
    },
];

const PLAYER_ECONOMY_VECTOR: &[StructuredRecordVectorFieldSchema] =
    &[StructuredRecordVectorFieldSchema {
        field: "ladder_score",
        offset: 0.0,
        scale: 0.001,
    }];

const PLAYER_SERVER_EDGES: &[StructuredReferenceGraphEdgeSchema] = &[
    StructuredReferenceGraphEdgeSchema {
        src: "player-alpha",
        dst: "server-na",
        weight: 1.0,
    },
    StructuredReferenceGraphEdgeSchema {
        src: "player-beta",
        dst: "server-eu",
        weight: 1.0,
    },
];

const PLAYER_ECONOMY_METADATA: &[StructuredEntityLensMetadata] = &[
    StructuredEntityLensMetadata::Field {
        field: "inventory_refs",
        metadata: StructuredFieldLensMetadata::Set {
            fields: &["inventory_refs"],
            vocabulary: &["potion", "rare_sword", "shield", "town_portal"],
            separator: "|",
        },
    },
    StructuredEntityLensMetadata::Field {
        field: "scarcity_tier",
        metadata: StructuredFieldLensMetadata::Ordinal {
            levels: &["common", "uncommon", "rare", "epic", "legendary"],
        },
    },
    StructuredEntityLensMetadata::RecordVector {
        name: "ladder_score_profile",
        fields: PLAYER_ECONOMY_VECTOR,
    },
    StructuredEntityLensMetadata::ReferenceGraph {
        name: "player_server_graph",
        entity_field: "player_id",
        relation_fields: &["server_ref"],
        edges: PLAYER_SERVER_EDGES,
    },
];
