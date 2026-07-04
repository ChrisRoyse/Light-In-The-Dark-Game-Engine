use std::collections::BTreeMap;

use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Modality, Panel, Result, SlotShape,
    StructuredEntitySchema, StructuredFieldLensMetadata, StructuredFieldSchema, StructuredFieldTag,
    StructuredSchemaCatalog,
};
use serde::Serialize;

use crate::{
    AlgorithmicPanelLens, PanelLensRuntime, PanelSlotSpec, PanelTemplate, ScalarFieldNormalization,
    instantiate_panel,
    structured_panel_metadata::{
        categorical_buckets, classify_field_lens_kinds, effective_field_metadata, ordinal_levels,
        push_entity_lens_metadata_routes, set_metadata,
    },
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
    ReferenceGraph,
    TextExact,
    TextEmbedding,
    VectorDense,
    HashedFeature,
    RecordVector,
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
            Self::ReferenceGraph => "reference_graph",
            Self::TextExact => "text_exact",
            Self::TextEmbedding => "text_embedding",
            Self::VectorDense => "vector_dense",
            Self::HashedFeature => "hashed_feature",
            Self::RecordVector => "record_vector",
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
        metadata: StructuredFieldLensMetadata,
    ) -> Result<PanelLensRuntime> {
        match self {
            Self::TextEmbedding => Ok(PanelLensRuntime::Registry {
                name: STRUCTURED_TEXT_EMBEDDING_LENS.to_string(),
            }),
            Self::TemporalRecency => Ok(PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::TemporalRecent,
            }),
            Self::TemporalPeriodic => Ok(PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::TemporalPeriodic,
            }),
            Self::TemporalPosition => Ok(PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::TemporalPositional,
            }),
            Self::ScalarRaw => Ok(PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::ScalarField {
                    field: field.name.to_string(),
                    normalization: ScalarFieldNormalization::Raw,
                },
            }),
            Self::ScalarMinMax => Ok(PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::ScalarField {
                    field: field.name.to_string(),
                    normalization: ScalarFieldNormalization::MinMax { min: 0.0, max: 1.0 },
                },
            }),
            Self::ScalarZScore => Ok(PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::ScalarField {
                    field: field.name.to_string(),
                    normalization: ScalarFieldNormalization::ZScore {
                        mean: 0.0,
                        std_dev: 1.0,
                    },
                },
            }),
            Self::BooleanScalar => Ok(PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Boolean {
                    field: field.name.to_string(),
                },
            }),
            Self::CategoricalOneHot => Ok(PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::CategoricalOneHot {
                    field: field.name.to_string(),
                    buckets: categorical_buckets(metadata, field.name)?,
                },
            }),
            Self::OrdinalPosition => Ok(PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::Ordinal {
                    field: field.name.to_string(),
                    levels: ordinal_levels(metadata, field.name)?,
                },
            }),
            Self::SetBag => {
                let (fields, vocabulary, separator) = set_metadata(metadata, field.name)?;
                Ok(PanelLensRuntime::Algorithmic {
                    lens: AlgorithmicPanelLens::SetBag {
                        fields,
                        vocabulary,
                        separator,
                    },
                })
            }
            Self::ReferenceHash
            | Self::HierarchyPath
            | Self::TextExact
            | Self::VectorDense
            | Self::HashedFeature => Ok(PanelLensRuntime::Algorithmic {
                lens: AlgorithmicPanelLens::HashedFeature {
                    field: field.name.to_string(),
                    dim: 4096,
                    salt: format!(
                        "{panel_name}:{}:{}:{}",
                        entity.domain, entity.entity_type, field.name
                    ),
                },
            }),
            Self::ReferenceGraph | Self::RecordVector => Err(panel_error(format!(
                "structured field {}.{} cannot build entity-level lens kind {:?}",
                entity.entity_type, field.name, self
            ))),
        }
    }

    fn output(self, metadata: StructuredFieldLensMetadata) -> Result<SlotShape> {
        match self {
            Self::ScalarRaw
            | Self::ScalarMinMax
            | Self::ScalarZScore
            | Self::BooleanScalar
            | Self::TemporalRecency
            | Self::OrdinalPosition => Ok(SlotShape::Dense(1)),
            Self::TemporalPeriodic => Ok(SlotShape::Dense(2)),
            Self::TemporalPosition => Ok(SlotShape::Dense(4)),
            Self::TextEmbedding => Ok(SlotShape::Dense(768)),
            Self::CategoricalOneHot => Ok(SlotShape::Dense(
                categorical_buckets(metadata, self.as_str())?.len() as u32,
            )),
            Self::SetBag => {
                let (_, vocabulary, _) = set_metadata(metadata, self.as_str())?;
                Ok(SlotShape::Sparse(vocabulary.len() as u32))
            }
            Self::ReferenceGraph => Ok(SlotShape::Dense(4)),
            Self::RecordVector => Err(panel_error(
                "record vector output is derived from entity metadata fields",
            )),
            Self::VectorDense
            | Self::ReferenceHash
            | Self::HierarchyPath
            | Self::TextExact
            | Self::HashedFeature => Ok(SlotShape::Dense(4096)),
        }
    }

    pub const fn modality(self) -> Modality {
        match self {
            Self::TextEmbedding => Modality::Text,
            _ => Modality::Structured,
        }
    }

    pub const fn is_temporal(self) -> bool {
        matches!(
            self,
            Self::TemporalRecency | Self::TemporalPeriodic | Self::TemporalPosition
        )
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
        "ordinal" => Ok(&[StructuredPanelLensKind::HashedFeature]),
        "categorical" => Ok(&[StructuredPanelLensKind::HashedFeature]),
        "bool" => Ok(classify_structured_field_tag(StructuredFieldTag::Bool)),
        "id-ref" => Ok(classify_structured_field_tag(StructuredFieldTag::IdRef)),
        "text" => Ok(classify_structured_field_tag(StructuredFieldTag::Text)),
        "vector" => Ok(&[StructuredPanelLensKind::HashedFeature]),
        "temporal" => Ok(classify_structured_field_tag(StructuredFieldTag::Temporal)),
        "set" => Ok(&[StructuredPanelLensKind::HashedFeature]),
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
        StructuredFieldTag::Ordinal => &[StructuredPanelLensKind::HashedFeature],
        StructuredFieldTag::Categorical => &[StructuredPanelLensKind::HashedFeature],
        StructuredFieldTag::Bool => &[StructuredPanelLensKind::BooleanScalar],
        StructuredFieldTag::IdRef => &[StructuredPanelLensKind::ReferenceHash],
        StructuredFieldTag::Text => &[
            StructuredPanelLensKind::TextExact,
            StructuredPanelLensKind::TextEmbedding,
        ],
        StructuredFieldTag::Vector => &[StructuredPanelLensKind::HashedFeature],
        StructuredFieldTag::Temporal => &[
            StructuredPanelLensKind::TemporalRecency,
            StructuredPanelLensKind::TemporalPeriodic,
            StructuredPanelLensKind::TemporalPosition,
        ],
        StructuredFieldTag::Set => &[StructuredPanelLensKind::HashedFeature],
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
        push_entity_lens_metadata_routes(&name, entity, &mut slots, &mut decisions)?;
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
        let metadata = effective_field_metadata(entity, field)?;
        for lens in &lenses {
            let runtime = lens
                .lens_kind
                .runtime(panel_name, entity, field, metadata)?;
            let slot = if lens.lens_kind.is_temporal() {
                let crate::PanelLensRuntime::Algorithmic { lens: runtime_lens } = runtime else {
                    return Err(panel_error(format!(
                        "structured temporal field {}.{} resolved to non-algorithmic runtime",
                        entity.entity_type, field.name
                    )));
                };
                PanelSlotSpec::temporal(lens.slot_name.clone(), runtime_lens, lens.output)
            } else {
                PanelSlotSpec::content(lens.slot_name.clone(), runtime, lens.output, lens.modality)
            };
            slots.push(slot);
        }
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
    let metadata = effective_field_metadata(entity, field)?;
    let kinds = classify_field_lens_kinds(field.tag, metadata)?;
    if kinds.is_empty() {
        return Err(panel_error(format!(
            "structured field {}.{} has no candidate lenses",
            entity.entity_type, field.name
        )));
    }
    kinds
        .iter()
        .map(|kind| {
            let slot_name = format!(
                "{}.{}.{}.{}",
                entity.domain,
                entity.entity_type,
                field.name,
                kind.as_str()
            );
            Ok(StructuredFieldLensDecision {
                slot_name: format!("{panel_name}.{slot_name}"),
                lens_kind: *kind,
                route: kind.route(),
                output: kind.output(metadata)?,
                modality: kind.modality(),
            })
        })
        .collect()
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
