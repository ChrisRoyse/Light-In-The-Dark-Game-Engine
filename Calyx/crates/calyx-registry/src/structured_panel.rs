use std::collections::BTreeMap;

use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Modality, Panel, Result, SlotShape,
    StructuredEntitySchema, StructuredFieldSchema, StructuredFieldTag, StructuredSchemaCatalog,
};
use serde::Serialize;

use crate::{
    AlgorithmicPanelLens, PanelLensRuntime, PanelSlotSpec, PanelTemplate, ScalarFieldNormalization,
    instantiate_panel,
};

pub const STRUCTURED_TEXT_EMBEDDING_LENS: &str = "structured_text_embedding";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StructuredFieldRoute {
    Encode,
    Embed,
    Dual,
}

impl StructuredFieldRoute {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Encode => "encode",
            Self::Embed => "embed",
            Self::Dual => "dual",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StructuredPanelLensKind {
    ScalarRaw,
    ScalarMinMax,
    ScalarZScore,
    OrdinalPosition,
    CategoricalOneHot,
    BooleanScalar,
    ReferenceHash,
    TextExact,
    TextEmbedding,
    VectorDense,
    TemporalRecency,
    TemporalPeriodic,
    TemporalPosition,
    SetBag,
    HierarchyPath,
}

impl StructuredPanelLensKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ScalarRaw => "scalar_raw",
            Self::ScalarMinMax => "scalar_min_max",
            Self::ScalarZScore => "scalar_z_score",
            Self::OrdinalPosition => "ordinal_position",
            Self::CategoricalOneHot => "categorical_one_hot",
            Self::BooleanScalar => "boolean_scalar",
            Self::ReferenceHash => "reference_hash",
            Self::TextExact => "text_exact",
            Self::TextEmbedding => "text_embedding",
            Self::VectorDense => "vector_dense",
            Self::TemporalRecency => "temporal_recency",
            Self::TemporalPeriodic => "temporal_periodic",
            Self::TemporalPosition => "temporal_position",
            Self::SetBag => "set_bag",
            Self::HierarchyPath => "hierarchy_path",
        }
    }

    pub const fn route(self) -> StructuredFieldRoute {
        match self {
            Self::TextEmbedding => StructuredFieldRoute::Embed,
            _ => StructuredFieldRoute::Encode,
        }
    }

    fn runtime(
        self,
        panel_name: &str,
        entity: &StructuredEntitySchema,
        field: &StructuredFieldSchema,
    ) -> PanelLensRuntime {
        match self {
            Self::TextEmbedding => PanelLensRuntime::Registry {
                name: STRUCTURED_TEXT_EMBEDDING_LENS.to_string(),
            },
            Self::TemporalRecency => PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::TemporalRecent,
            },
            Self::TemporalPeriodic => PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::TemporalPeriodic,
            },
            Self::TemporalPosition => PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::TemporalPositional,
            },
            Self::ScalarRaw => PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::ScalarField {
                    field: field.name.to_string(),
                    normalization: ScalarFieldNormalization::Raw,
                },
            },
            Self::ScalarMinMax => PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::ScalarField {
                    field: field.name.to_string(),
                    normalization: ScalarFieldNormalization::MinMax { min: 0.0, max: 1.0 },
                },
            },
            Self::ScalarZScore => PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::ScalarField {
                    field: field.name.to_string(),
                    normalization: ScalarFieldNormalization::ZScore {
                        mean: 0.0,
                        std_dev: 1.0,
                    },
                },
            },
            Self::BooleanScalar => PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Boolean {
                    field: field.name.to_string(),
                },
            },
            Self::CategoricalOneHot
            | Self::OrdinalPosition
            | Self::ReferenceHash
            | Self::SetBag
            | Self::HierarchyPath
            | Self::TextExact
            | Self::VectorDense => PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::HashedFeature {
                    field: field.name.to_string(),
                    dim: 4096,
                    salt: format!(
                        "{panel_name}:{}:{}:{}",
                        entity.domain, entity.entity_type, field.name
                    ),
                },
            },
        }
    }

    pub const fn output(self) -> SlotShape {
        match self {
            Self::ScalarRaw
            | Self::ScalarMinMax
            | Self::ScalarZScore
            | Self::BooleanScalar
            | Self::TemporalRecency
            | Self::TemporalPeriodic
            | Self::TemporalPosition => SlotShape::Dense(1),
            Self::TextEmbedding => SlotShape::Dense(768),
            Self::OrdinalPosition
            | Self::VectorDense
            | Self::CategoricalOneHot
            | Self::ReferenceHash
            | Self::SetBag
            | Self::HierarchyPath
            | Self::TextExact => SlotShape::Dense(4096),
        }
    }

    pub const fn modality(self) -> Modality {
        match self {
            Self::TextEmbedding => Modality::Text,
            _ => Modality::Structured,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StructuredFieldLensDecision {
    pub slot_name: String,
    pub lens_kind: StructuredPanelLensKind,
    pub route: StructuredFieldRoute,
    pub output: SlotShape,
    pub modality: Modality,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StructuredFieldRouteDecision {
    pub domain: String,
    pub entity_type: String,
    pub field_name: String,
    pub tag: StructuredFieldTag,
    pub route: StructuredFieldRoute,
    pub lenses: Vec<StructuredFieldLensDecision>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StructuredPanelPlan {
    pub catalog_version: u64,
    pub name: String,
    pub domain: Option<String>,
    pub template: PanelTemplate,
    pub panel: Panel,
    pub decisions: Vec<StructuredFieldRouteDecision>,
}

impl StructuredPanelPlan {
    pub fn route_counts(&self) -> BTreeMap<&'static str, usize> {
        let mut counts = BTreeMap::new();
        for decision in &self.decisions {
            *counts.entry(decision.route.as_str()).or_default() += 1;
        }
        counts
    }

    pub fn slot_count_by_lens_kind(&self) -> BTreeMap<&'static str, usize> {
        let mut counts = BTreeMap::new();
        for decision in &self.decisions {
            for lens in &decision.lenses {
                *counts.entry(lens.lens_kind.as_str()).or_default() += 1;
            }
        }
        counts
    }
}

pub fn construct_structured_catalog_panel(
    catalog: &StructuredSchemaCatalog,
    created_at: u64,
) -> Result<StructuredPanelPlan> {
    construct_structured_panel(catalog, None, created_at)
}

pub fn construct_structured_domain_panel(
    catalog: &StructuredSchemaCatalog,
    domain: &str,
    created_at: u64,
) -> Result<StructuredPanelPlan> {
    if domain.trim().is_empty() {
        return Err(panel_error("structured panel domain must be non-empty"));
    }
    construct_structured_panel(catalog, Some(domain), created_at)
}

pub fn classify_structured_field_tag_name(tag: &str) -> Result<&'static [StructuredPanelLensKind]> {
    match tag {
        "numeric" => Ok(classify_structured_field_tag(StructuredFieldTag::Numeric)),
        "ordinal" => Ok(classify_structured_field_tag(StructuredFieldTag::Ordinal)),
        "categorical" => Ok(classify_structured_field_tag(
            StructuredFieldTag::Categorical,
        )),
        "bool" => Ok(classify_structured_field_tag(StructuredFieldTag::Bool)),
        "id-ref" => Ok(classify_structured_field_tag(StructuredFieldTag::IdRef)),
        "text" => Ok(classify_structured_field_tag(StructuredFieldTag::Text)),
        "vector" => Ok(classify_structured_field_tag(StructuredFieldTag::Vector)),
        "temporal" => Ok(classify_structured_field_tag(StructuredFieldTag::Temporal)),
        "set" => Ok(classify_structured_field_tag(StructuredFieldTag::Set)),
        "hierarchical" => Ok(classify_structured_field_tag(
            StructuredFieldTag::Hierarchical,
        )),
        other => Err(panel_error(format!(
            "unknown structured field tag {other}; extend classifier before ingest"
        ))),
    }
}

pub const fn classify_structured_field_tag(
    tag: StructuredFieldTag,
) -> &'static [StructuredPanelLensKind] {
    match tag {
        StructuredFieldTag::Numeric => &[
            StructuredPanelLensKind::ScalarRaw,
            StructuredPanelLensKind::ScalarMinMax,
            StructuredPanelLensKind::ScalarZScore,
        ],
        StructuredFieldTag::Ordinal => &[StructuredPanelLensKind::OrdinalPosition],
        StructuredFieldTag::Categorical => &[StructuredPanelLensKind::CategoricalOneHot],
        StructuredFieldTag::Bool => &[StructuredPanelLensKind::BooleanScalar],
        StructuredFieldTag::IdRef => &[StructuredPanelLensKind::ReferenceHash],
        StructuredFieldTag::Text => &[
            StructuredPanelLensKind::TextExact,
            StructuredPanelLensKind::TextEmbedding,
        ],
        StructuredFieldTag::Vector => &[StructuredPanelLensKind::VectorDense],
        StructuredFieldTag::Temporal => &[
            StructuredPanelLensKind::TemporalRecency,
            StructuredPanelLensKind::TemporalPeriodic,
            StructuredPanelLensKind::TemporalPosition,
        ],
        StructuredFieldTag::Set => &[StructuredPanelLensKind::SetBag],
        StructuredFieldTag::Hierarchical => &[StructuredPanelLensKind::HierarchyPath],
    }
}

fn construct_structured_panel(
    catalog: &StructuredSchemaCatalog,
    domain: Option<&str>,
    created_at: u64,
) -> Result<StructuredPanelPlan> {
    catalog.validate()?;
    let entities = catalog
        .entities
        .iter()
        .filter(|entity| domain.is_none_or(|wanted| entity.domain == wanted))
        .collect::<Vec<_>>();
    if entities.is_empty() {
        return Err(panel_error(format!(
            "structured panel domain {} has no entity schemas",
            domain.unwrap_or("<catalog>")
        )));
    }
    let name = domain.map_or_else(
        || format!("engine_structured_catalog_v{}", catalog.version),
        |domain| format!("engine_structured_{domain}_v{}", catalog.version),
    );
    let mut slots = Vec::new();
    let mut decisions = Vec::new();
    for entity in entities {
        push_entity_routes(&name, entity, &mut slots, &mut decisions)?;
    }
    if slots.len() > u16::MAX as usize {
        return Err(panel_error(format!(
            "structured panel {name} has {} slots, above u16 slot id capacity",
            slots.len()
        )));
    }
    let template = PanelTemplate {
        name: name.clone(),
        slots,
    };
    let panel = instantiate_panel(&template, created_at).panel;
    Ok(StructuredPanelPlan {
        catalog_version: catalog.version,
        name,
        domain: domain.map(str::to_string),
        template,
        panel,
        decisions,
    })
}

fn push_entity_routes(
    panel_name: &str,
    entity: &StructuredEntitySchema,
    slots: &mut Vec<PanelSlotSpec>,
    decisions: &mut Vec<StructuredFieldRouteDecision>,
) -> Result<()> {
    for field in entity.fields {
        let lenses = classify_field(panel_name, entity, field)?;
        let route = combined_route(&lenses)?;
        slots.extend(lenses.iter().map(|lens| {
            PanelSlotSpec::content(
                lens.slot_name.clone(),
                lens.lens_kind.runtime(panel_name, entity, field),
                lens.output,
                lens.modality,
            )
        }));
        decisions.push(StructuredFieldRouteDecision {
            domain: entity.domain.to_string(),
            entity_type: entity.entity_type.to_string(),
            field_name: field.name.to_string(),
            tag: field.tag,
            route,
            lenses,
        });
    }
    Ok(())
}

fn classify_field(
    panel_name: &str,
    entity: &StructuredEntitySchema,
    field: &StructuredFieldSchema,
) -> Result<Vec<StructuredFieldLensDecision>> {
    let kinds = classify_structured_field_tag_name(field.tag.as_str())?;
    if kinds.is_empty() {
        return Err(panel_error(format!(
            "structured field {}.{} has no candidate lenses",
            entity.entity_type, field.name
        )));
    }
    Ok(kinds
        .iter()
        .map(|kind| {
            let slot_name = format!(
                "{}.{}.{}.{}",
                entity.domain,
                entity.entity_type,
                field.name,
                kind.as_str()
            );
            StructuredFieldLensDecision {
                slot_name: format!("{panel_name}.{slot_name}"),
                lens_kind: *kind,
                route: kind.route(),
                output: kind.output(),
                modality: kind.modality(),
            }
        })
        .collect())
}

fn combined_route(lenses: &[StructuredFieldLensDecision]) -> Result<StructuredFieldRoute> {
    let has_encode = lenses
        .iter()
        .any(|lens| lens.route == StructuredFieldRoute::Encode);
    let has_embed = lenses
        .iter()
        .any(|lens| lens.route == StructuredFieldRoute::Embed);
    match (has_encode, has_embed) {
        (true, true) => Ok(StructuredFieldRoute::Dual),
        (true, false) => Ok(StructuredFieldRoute::Encode),
        (false, true) => Ok(StructuredFieldRoute::Embed),
        (false, false) => Err(panel_error("structured field has no route")),
    }
}

fn panel_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "extend the structured field classifier and regenerate the panel before ingest",
    }
}

#[cfg(test)]
mod tests {
    use calyx_core::engine_structured_schema_catalog;

    use super::*;

    #[test]
    fn real_engine_catalog_constructs_catalog_panel() {
        let catalog = engine_structured_schema_catalog();
        let plan = construct_structured_catalog_panel(&catalog, 17).unwrap();
        assert_eq!(plan.catalog_version, 1);
        assert_eq!(plan.decisions.len(), catalog.total_field_count());
        assert_eq!(plan.panel.slots.len(), plan.template.slots.len());
        assert_eq!(plan.panel.created_at, 17);
        assert!(plan.panel.slots.len() > plan.decisions.len());
        assert_eq!(plan.route_counts().get("dual").copied().unwrap_or(0), 6);
        assert_eq!(plan.route_counts().get("encode").copied().unwrap_or(0), 67);
        assert_eq!(
            plan.slot_count_by_lens_kind()
                .get("text_embedding")
                .copied()
                .unwrap_or(0),
            6
        );
    }

    #[test]
    fn domain_panel_filters_to_domain_entities() {
        let catalog = engine_structured_schema_catalog();
        let plan = construct_structured_domain_panel(&catalog, "object", 19).unwrap();
        assert_eq!(plan.domain.as_deref(), Some("object"));
        assert!(
            plan.decisions
                .iter()
                .all(|decision| decision.domain == "object")
        );
        assert!(
            plan.panel
                .slots
                .iter()
                .all(|slot| slot.slot_key.key().contains("object"))
        );
    }

    #[test]
    fn unknown_or_uncovered_inputs_fail_closed() {
        let unknown = classify_structured_field_tag_name("embedding-ish").unwrap_err();
        assert_eq!(unknown.code, CALYX_RECORD_SCHEMA_VIOLATION);

        let catalog = engine_structured_schema_catalog();
        let missing = construct_structured_domain_panel(&catalog, "nonexistent", 1).unwrap_err();
        assert_eq!(missing.code, CALYX_RECORD_SCHEMA_VIOLATION);

        let blank = construct_structured_domain_panel(&catalog, " ", 1).unwrap_err();
        assert_eq!(blank.code, CALYX_RECORD_SCHEMA_VIOLATION);
    }
}
