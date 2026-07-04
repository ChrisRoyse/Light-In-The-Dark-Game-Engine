use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Modality, Result, SlotShape,
    StructuredEntityLensMetadata, StructuredEntitySchema, StructuredFieldLensMetadata,
    StructuredFieldSchema, StructuredFieldTag, StructuredRecordVectorFieldSchema,
    StructuredReferenceGraphEdgeSchema,
};

use crate::{
    AlgorithmicPanelLens, PanelLensRuntime, PanelSlotSpec, RecordVectorField, ReferenceGraphEdge,
    StructuredFieldLensDecision, StructuredFieldRoute, StructuredFieldRouteDecision,
    StructuredPanelLensKind,
};

pub(crate) fn push_entity_lens_metadata_routes(
    panel_name: &str,
    entity: &StructuredEntitySchema,
    slots: &mut Vec<PanelSlotSpec>,
    decisions: &mut Vec<StructuredFieldRouteDecision>,
) -> Result<()> {
    for metadata in entity.lens_metadata {
        match metadata {
            StructuredEntityLensMetadata::Field { .. } => {}
            StructuredEntityLensMetadata::RecordVector { name, fields } => {
                let lens = StructuredFieldLensDecision {
                    slot_name: entity_lens_slot_name(
                        panel_name,
                        entity,
                        name,
                        StructuredPanelLensKind::RecordVector,
                    ),
                    lens_kind: StructuredPanelLensKind::RecordVector,
                    route: StructuredFieldRoute::Encode,
                    output: SlotShape::Dense(fields.len() as u32),
                    modality: Modality::Structured,
                };
                slots.push(PanelSlotSpec::content(
                    lens.slot_name.clone(),
                    PanelLensRuntime::Algorithmic {
                        lens: AlgorithmicPanelLens::RecordVector {
                            fields: record_vector_fields(fields),
                        },
                    },
                    lens.output,
                    lens.modality,
                ));
                decisions.push(entity_lens_decision(
                    entity,
                    name,
                    StructuredFieldTag::Vector,
                    lens,
                ));
            }
            StructuredEntityLensMetadata::ReferenceGraph {
                name,
                entity_field,
                relation_fields,
                edges,
            } => {
                let lens = StructuredFieldLensDecision {
                    slot_name: entity_lens_slot_name(
                        panel_name,
                        entity,
                        name,
                        StructuredPanelLensKind::ReferenceGraph,
                    ),
                    lens_kind: StructuredPanelLensKind::ReferenceGraph,
                    route: StructuredFieldRoute::Encode,
                    output: SlotShape::Dense(4),
                    modality: Modality::Structured,
                };
                slots.push(PanelSlotSpec::content(
                    lens.slot_name.clone(),
                    PanelLensRuntime::Algorithmic {
                        lens: AlgorithmicPanelLens::ReferenceGraph {
                            entity_field: (*entity_field).to_string(),
                            relation_fields: string_vec(relation_fields),
                            edges: reference_graph_edges(edges),
                        },
                    },
                    lens.output,
                    lens.modality,
                ));
                decisions.push(entity_lens_decision(
                    entity,
                    name,
                    StructuredFieldTag::IdRef,
                    lens,
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn classify_field_lens_kinds(
    tag: StructuredFieldTag,
    metadata: StructuredFieldLensMetadata,
) -> Result<&'static [StructuredPanelLensKind]> {
    match tag {
        StructuredFieldTag::Numeric => Ok(&[
            StructuredPanelLensKind::ScalarRaw,
            StructuredPanelLensKind::ScalarMinMax,
            StructuredPanelLensKind::ScalarZScore,
        ]),
        StructuredFieldTag::Ordinal => match metadata {
            StructuredFieldLensMetadata::Ordinal { .. } => {
                Ok(&[StructuredPanelLensKind::OrdinalPosition])
            }
            StructuredFieldLensMetadata::None => Ok(&[StructuredPanelLensKind::HashedFeature]),
            _ => Err(panel_error(
                "ordinal structured field has non-ordinal frozen metadata",
            )),
        },
        StructuredFieldTag::Categorical => match metadata {
            StructuredFieldLensMetadata::Categorical { .. } => {
                Ok(&[StructuredPanelLensKind::CategoricalOneHot])
            }
            StructuredFieldLensMetadata::None => Ok(&[StructuredPanelLensKind::HashedFeature]),
            _ => Err(panel_error(
                "categorical structured field has non-categorical frozen metadata",
            )),
        },
        StructuredFieldTag::Bool => Ok(&[StructuredPanelLensKind::BooleanScalar]),
        StructuredFieldTag::IdRef => Ok(&[StructuredPanelLensKind::ReferenceHash]),
        StructuredFieldTag::Text => Ok(&[
            StructuredPanelLensKind::TextExact,
            StructuredPanelLensKind::TextEmbedding,
        ]),
        StructuredFieldTag::Vector => Ok(&[StructuredPanelLensKind::HashedFeature]),
        StructuredFieldTag::Temporal => Ok(&[
            StructuredPanelLensKind::TemporalRecency,
            StructuredPanelLensKind::TemporalPeriodic,
            StructuredPanelLensKind::TemporalPosition,
        ]),
        StructuredFieldTag::Set => match metadata {
            StructuredFieldLensMetadata::Set { .. } => Ok(&[StructuredPanelLensKind::SetBag]),
            StructuredFieldLensMetadata::None => Ok(&[StructuredPanelLensKind::HashedFeature]),
            _ => Err(panel_error(
                "set structured field has non-set frozen metadata",
            )),
        },
        StructuredFieldTag::Hierarchical => Ok(&[StructuredPanelLensKind::HierarchyPath]),
    }
}

pub(crate) fn effective_field_metadata(
    entity: &StructuredEntitySchema,
    field: &StructuredFieldSchema,
) -> Result<StructuredFieldLensMetadata> {
    if !field.lens_metadata.is_none() {
        return Ok(field.lens_metadata);
    }
    let mut found = StructuredFieldLensMetadata::None;
    for metadata in entity.lens_metadata {
        if let StructuredEntityLensMetadata::Field {
            field: metadata_field,
            metadata,
        } = metadata
            && *metadata_field == field.name
        {
            if !found.is_none() {
                return Err(panel_error(format!(
                    "structured field {}.{} has duplicate effective lens metadata",
                    entity.entity_type, field.name
                )));
            }
            found = *metadata;
        }
    }
    Ok(found)
}

pub(crate) fn categorical_buckets(
    metadata: StructuredFieldLensMetadata,
    field: &str,
) -> Result<Vec<String>> {
    let StructuredFieldLensMetadata::Categorical { buckets } = metadata else {
        return Err(panel_error(format!(
            "structured field {field} requires categorical bucket metadata"
        )));
    };
    Ok(string_vec(buckets))
}

pub(crate) fn ordinal_levels(
    metadata: StructuredFieldLensMetadata,
    field: &str,
) -> Result<Vec<String>> {
    let StructuredFieldLensMetadata::Ordinal { levels } = metadata else {
        return Err(panel_error(format!(
            "structured field {field} requires ordinal level metadata"
        )));
    };
    Ok(string_vec(levels))
}

pub(crate) fn set_metadata(
    metadata: StructuredFieldLensMetadata,
    field: &str,
) -> Result<(Vec<String>, Vec<String>, String)> {
    let StructuredFieldLensMetadata::Set {
        fields,
        vocabulary,
        separator,
    } = metadata
    else {
        return Err(panel_error(format!(
            "structured field {field} requires set vocabulary metadata"
        )));
    };
    Ok((
        string_vec(fields),
        string_vec(vocabulary),
        separator.to_string(),
    ))
}

fn entity_lens_decision(
    entity: &StructuredEntitySchema,
    name: &str,
    tag: StructuredFieldTag,
    lens: StructuredFieldLensDecision,
) -> StructuredFieldRouteDecision {
    StructuredFieldRouteDecision {
        domain: entity.domain.to_string(),
        entity_type: entity.entity_type.to_string(),
        field_name: name.to_string(),
        tag,
        route: StructuredFieldRoute::Encode,
        lenses: vec![lens],
    }
}

fn entity_lens_slot_name(
    panel_name: &str,
    entity: &StructuredEntitySchema,
    name: &str,
    kind: StructuredPanelLensKind,
) -> String {
    format!(
        "{panel_name}.{}.{}.{}.{}",
        entity.domain,
        entity.entity_type,
        name,
        kind.as_str()
    )
}

fn record_vector_fields(fields: &[StructuredRecordVectorFieldSchema]) -> Vec<RecordVectorField> {
    fields
        .iter()
        .map(|field| RecordVectorField {
            field: field.field.to_string(),
            offset: field.offset,
            scale: field.scale,
        })
        .collect()
}

fn reference_graph_edges(edges: &[StructuredReferenceGraphEdgeSchema]) -> Vec<ReferenceGraphEdge> {
    edges
        .iter()
        .map(|edge| ReferenceGraphEdge {
            src: edge.src.to_string(),
            dst: edge.dst.to_string(),
            weight: edge.weight,
        })
        .collect()
}

fn string_vec(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}

fn panel_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "extend frozen structured lens metadata and regenerate the panel before ingest",
    }
}
