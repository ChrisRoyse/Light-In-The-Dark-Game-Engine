//! Engine structured-data schema catalog.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

pub use crate::structured_schema_data::{
    ENGINE_STRUCTURED_SCHEMA_CATALOG_VERSION, ENGINE_STRUCTURED_SCHEMA_REQUIRED_DOMAINS,
};
pub use crate::structured_schema_sources::ENGINE_STRUCTURED_SCHEMA_REQUIRED_SOURCE_PATHS;
use crate::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Result, StructuredEntityLensMetadata,
    StructuredFieldLensMetadata, StructuredRecord, StructuredValue,
    structured_schema_metadata::{
        field_metadata_manifest, lens_metadata_manifest, validate_entity_lens_metadata,
        validate_field_lens_metadata_for_tag,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum StructuredFieldTag {
    Numeric,
    Ordinal,
    Categorical,
    Bool,
    IdRef,
    Text,
    Vector,
    Temporal,
    Set,
    Hierarchical,
}

impl StructuredFieldTag {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Numeric => "numeric",
            Self::Ordinal => "ordinal",
            Self::Categorical => "categorical",
            Self::Bool => "bool",
            Self::IdRef => "id-ref",
            Self::Text => "text",
            Self::Vector => "vector",
            Self::Temporal => "temporal",
            Self::Set => "set",
            Self::Hierarchical => "hierarchical",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct StructuredFieldSchema {
    pub name: &'static str,
    pub tag: StructuredFieldTag,
    pub required: bool,
    pub meaning: &'static str,
    pub lens_metadata: StructuredFieldLensMetadata,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StructuredEntitySchema {
    pub domain: &'static str,
    pub entity_type: &'static str,
    pub current_sources: &'static [&'static str],
    pub fields: &'static [StructuredFieldSchema],
    pub lens_metadata: &'static [StructuredEntityLensMetadata],
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StructuredSchemaCatalog {
    pub version: u64,
    pub entities: Vec<StructuredEntitySchema>,
}

pub fn engine_structured_schema_catalog() -> StructuredSchemaCatalog {
    StructuredSchemaCatalog {
        version: ENGINE_STRUCTURED_SCHEMA_CATALOG_VERSION,
        entities: crate::structured_schema_data::engine_entities(),
    }
}

impl StructuredSchemaCatalog {
    pub fn validate(&self) -> Result<()> {
        if self.version != ENGINE_STRUCTURED_SCHEMA_CATALOG_VERSION {
            return Err(schema_error(
                "engine structured schema catalog version mismatch",
            ));
        }
        if self.entities.is_empty() {
            return Err(schema_error("engine structured schema catalog is empty"));
        }
        let mut entity_keys = BTreeSet::new();
        let mut domains = BTreeSet::new();
        let mut sources = BTreeSet::new();
        let mut tags = BTreeSet::new();
        for entity in &self.entities {
            validate_name("domain", entity.domain)?;
            validate_name("entity_type", entity.entity_type)?;
            if !entity_keys.insert((entity.domain, entity.entity_type)) {
                return Err(schema_error(format!(
                    "duplicate structured entity schema {}:{}",
                    entity.domain, entity.entity_type
                )));
            }
            domains.insert(entity.domain);
            validate_sources(entity, &mut sources)?;
            validate_fields(entity, &mut tags)?;
            validate_entity_lens_metadata(entity.entity_type, entity.fields, entity.lens_metadata)?;
        }
        for domain in ENGINE_STRUCTURED_SCHEMA_REQUIRED_DOMAINS {
            if !domains.contains(domain) {
                return Err(schema_error(format!(
                    "engine structured schema catalog missing required domain {domain}"
                )));
            }
        }
        for source in ENGINE_STRUCTURED_SCHEMA_REQUIRED_SOURCE_PATHS {
            if !sources.contains(source) {
                return Err(schema_error(format!(
                    "engine structured schema catalog missing source path {source}"
                )));
            }
        }
        for tag in crate::structured_schema_data::required_tags() {
            if !tags.contains(tag) {
                return Err(schema_error(format!(
                    "engine structured schema catalog missing field tag {}",
                    tag.as_str()
                )));
            }
        }
        Ok(())
    }

    pub fn to_structured_records(&self) -> Result<Vec<StructuredRecord>> {
        self.validate()?;
        self.entities
            .iter()
            .map(|entity| {
                let mut fields = BTreeMap::new();
                fields.insert(
                    "catalog_version".to_string(),
                    StructuredValue::U64(self.version),
                );
                fields.insert(
                    "current_sources".to_string(),
                    StructuredValue::Text(entity.current_sources.join("|")),
                );
                fields.insert(
                    "domain".to_string(),
                    StructuredValue::Text(entity.domain.to_string()),
                );
                fields.insert(
                    "entity_type".to_string(),
                    StructuredValue::Text(entity.entity_type.to_string()),
                );
                fields.insert(
                    "field_count".to_string(),
                    StructuredValue::U64(entity.fields.len() as u64),
                );
                fields.insert(
                    "field_manifest".to_string(),
                    StructuredValue::Text(field_manifest(entity.fields)),
                );
                fields.insert(
                    "lens_metadata".to_string(),
                    StructuredValue::Text(lens_metadata_manifest(entity.lens_metadata)),
                );
                fields.insert(
                    "lens_metadata_count".to_string(),
                    StructuredValue::U64(entity.lens_metadata.len() as u64),
                );
                fields.insert(
                    "source_count".to_string(),
                    StructuredValue::U64(entity.current_sources.len() as u64),
                );
                fields.insert(
                    "tag_counts".to_string(),
                    StructuredValue::Text(tag_counts(entity.fields)),
                );
                StructuredRecord::new(
                    format!(
                        "engine_schema_catalog.{}.{}",
                        entity.domain, entity.entity_type
                    ),
                    fields,
                )
            })
            .collect()
    }

    pub fn domain_count(&self) -> usize {
        self.entities
            .iter()
            .map(|entity| entity.domain)
            .collect::<BTreeSet<_>>()
            .len()
    }

    pub fn total_field_count(&self) -> usize {
        self.entities.iter().map(|entity| entity.fields.len()).sum()
    }

    pub fn covered_source_paths(&self) -> BTreeSet<&'static str> {
        self.entities
            .iter()
            .flat_map(|entity| entity.current_sources.iter().copied())
            .collect()
    }
}

fn validate_sources(
    entity: &StructuredEntitySchema,
    sources: &mut BTreeSet<&'static str>,
) -> Result<()> {
    if entity.current_sources.is_empty() {
        return Err(schema_error(format!(
            "structured entity {} has no source paths",
            entity.entity_type
        )));
    }
    for source in entity.current_sources {
        validate_name("source_path", source)?;
        sources.insert(*source);
    }
    Ok(())
}

fn validate_fields(
    entity: &StructuredEntitySchema,
    tags: &mut BTreeSet<StructuredFieldTag>,
) -> Result<()> {
    if entity.fields.is_empty() {
        return Err(schema_error(format!(
            "structured entity {} has no fields",
            entity.entity_type
        )));
    }
    let mut field_names = BTreeSet::new();
    for field in entity.fields {
        validate_name("field_name", field.name)?;
        validate_name("field_meaning", field.meaning)?;
        validate_field_lens_metadata_for_tag(field.name, field.tag, field.lens_metadata)?;
        if !field_names.insert(field.name) {
            return Err(schema_error(format!(
                "duplicate structured field {}.{}",
                entity.entity_type, field.name
            )));
        }
        tags.insert(field.tag);
    }
    Ok(())
}

pub(crate) fn entity(
    domain: &'static str,
    entity_type: &'static str,
    current_sources: &'static [&'static str],
    fields: &'static [StructuredFieldSchema],
) -> StructuredEntitySchema {
    StructuredEntitySchema {
        domain,
        entity_type,
        current_sources,
        fields,
        lens_metadata: crate::structured_schema_metadata::entity_lens_metadata(domain, entity_type),
    }
}

pub(crate) const fn field(
    name: &'static str,
    tag: StructuredFieldTag,
    required: bool,
    meaning: &'static str,
) -> StructuredFieldSchema {
    StructuredFieldSchema {
        name,
        tag,
        required,
        meaning,
        lens_metadata: StructuredFieldLensMetadata::None,
    }
}

fn field_manifest(fields: &[StructuredFieldSchema]) -> String {
    fields
        .iter()
        .map(|field| {
            format!(
                "{}:{}:{}:{}:{}",
                field.name,
                field.tag.as_str(),
                if field.required {
                    "required"
                } else {
                    "optional"
                },
                field.meaning,
                field_metadata_manifest(field.lens_metadata)
            )
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn tag_counts(fields: &[StructuredFieldSchema]) -> String {
    let mut counts = BTreeMap::<StructuredFieldTag, usize>::new();
    for field in fields {
        *counts.entry(field.tag).or_default() += 1;
    }
    counts
        .into_iter()
        .map(|(tag, count)| format!("{}={count}", tag.as_str()))
        .collect::<Vec<_>>()
        .join(";")
}

fn validate_name(kind: &str, value: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(schema_error(format!("{kind} must be non-empty")));
    }
    Ok(())
}

fn schema_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "repair the engine structured schema catalog before ingesting structured data",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_SOURCE_X: &[&str] = &["x"];
    const TEST_SOURCE_Y: &[&str] = &["y"];
    const TEST_FIELD: &[StructuredFieldSchema] =
        &[field("id", StructuredFieldTag::Text, true, "id")];
    const EMPTY_FIELD: &[StructuredFieldSchema] =
        &[field("", StructuredFieldTag::Text, true, "bad")];

    #[test]
    fn engine_catalog_validates_required_domains_tags_and_sources() {
        let catalog = engine_structured_schema_catalog();
        catalog.validate().unwrap();
        assert_eq!(catalog.version, ENGINE_STRUCTURED_SCHEMA_CATALOG_VERSION);
        assert_eq!(catalog.domain_count(), 9);
        assert_eq!(catalog.covered_source_paths().len(), 56);
        assert!(catalog.total_field_count() >= 70);
    }

    #[test]
    fn engine_catalog_records_are_structured_inputs() {
        let catalog = engine_structured_schema_catalog();
        let records = catalog.to_structured_records().unwrap();
        assert_eq!(records.len(), catalog.entities.len());
        for record in records {
            let input = record.to_input().unwrap();
            assert_eq!(input.modality, crate::Modality::Structured);
            assert!(input.bytes.starts_with(b"CXSTRC01"));
        }
    }

    #[test]
    fn catalog_edges_fail_closed() {
        let empty = StructuredSchemaCatalog {
            version: ENGINE_STRUCTURED_SCHEMA_CATALOG_VERSION,
            entities: Vec::new(),
        }
        .validate()
        .unwrap_err();
        assert_eq!(empty.code, CALYX_RECORD_SCHEMA_VIOLATION);

        let duplicate = StructuredSchemaCatalog {
            version: ENGINE_STRUCTURED_SCHEMA_CATALOG_VERSION,
            entities: vec![
                entity("object", "game_object", TEST_SOURCE_X, TEST_FIELD),
                entity("object", "game_object", TEST_SOURCE_Y, TEST_FIELD),
            ],
        }
        .validate()
        .unwrap_err();
        assert_eq!(duplicate.code, CALYX_RECORD_SCHEMA_VIOLATION);

        let invalid = StructuredSchemaCatalog {
            version: ENGINE_STRUCTURED_SCHEMA_CATALOG_VERSION,
            entities: vec![entity("object", "bad", TEST_SOURCE_X, EMPTY_FIELD)],
        }
        .validate()
        .unwrap_err();
        assert_eq!(invalid.code, CALYX_RECORD_SCHEMA_VIOLATION);
    }
}
