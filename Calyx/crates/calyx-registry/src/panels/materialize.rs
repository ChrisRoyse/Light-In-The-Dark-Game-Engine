use calyx_core::{CalyxError, Lens, Panel, QuantPolicy, Result, SlotShape, SlotState};

use crate::frozen::FrozenLensContract;
use crate::spec::{LensRuntime, LensSpec, default_recall_delta};
use crate::{
    AlgorithmicLens, BooleanLens, CategoricalOneHotLens, DerivedFeatureLens, HashedFeatureLens,
    OrdinalLens, RecordVectorLens, ReferenceGraphLens, Registry, ScalarFieldLens, SetBagLens,
};
use crate::{
    DecayFunction, E2RecencyConfig, E2RecencyLens, E3PeriodicConfig, E3PeriodicLens,
    E4PositionalConfig, E4PositionalLens, PeriodicOptions, SequenceOptions,
};

use super::{
    AlgorithmicPanelLens, PanelLensRuntime, PanelSlotSpec, PanelTemplate, instantiate_panel,
};

#[derive(Clone)]
pub struct MaterializedPanelTemplate {
    pub template_name: String,
    pub panel: Panel,
    pub registry: Registry,
    pub registered_lenses_added: usize,
    pub inactive_unmaterialized_slots: Vec<String>,
}

pub fn materialize_panel_template(
    template: &PanelTemplate,
    created_at: u64,
) -> Result<MaterializedPanelTemplate> {
    let mut instantiated = instantiate_panel(template, created_at);
    let mut registry = Registry::new();
    let mut inactive_unmaterialized_slots = Vec::new();

    for (slot, spec) in instantiated.panel.slots.iter_mut().zip(&template.slots) {
        let Some(lens) = materialize_algorithmic_content_lens(template, spec, created_at)? else {
            slot.state = SlotState::Parked;
            inactive_unmaterialized_slots.push(spec.name.clone());
            continue;
        };
        let contract = lens.contract().clone();
        let runtime = lens.runtime();
        let lens_id = match lens {
            MaterializedAlgorithmicLens::Algorithmic { lens, .. } => registry
                .register_frozen_with_spec(
                    lens,
                    contract.clone(),
                    spec_from_contract(spec, runtime, &contract),
                )?,
            MaterializedAlgorithmicLens::ScalarField(lens) => registry.register_frozen_with_spec(
                lens,
                contract.clone(),
                spec_from_contract(spec, runtime, &contract),
            )?,
            MaterializedAlgorithmicLens::CategoricalOneHot(lens) => registry
                .register_frozen_with_spec(
                    lens,
                    contract.clone(),
                    spec_from_contract(spec, runtime, &contract),
                )?,
            MaterializedAlgorithmicLens::Ordinal(lens) => registry.register_frozen_with_spec(
                lens,
                contract.clone(),
                spec_from_contract(spec, runtime, &contract),
            )?,
            MaterializedAlgorithmicLens::Boolean(lens) => registry.register_frozen_with_spec(
                lens,
                contract.clone(),
                spec_from_contract(spec, runtime, &contract),
            )?,
            MaterializedAlgorithmicLens::RecordVector(lens) => registry.register_frozen_with_spec(
                lens,
                contract.clone(),
                spec_from_contract(spec, runtime, &contract),
            )?,
            MaterializedAlgorithmicLens::HashedFeature(lens) => registry
                .register_frozen_with_spec(
                    lens,
                    contract.clone(),
                    spec_from_contract(spec, runtime, &contract),
                )?,
            MaterializedAlgorithmicLens::ReferenceGraph(lens) => registry
                .register_frozen_with_spec(
                    lens,
                    contract.clone(),
                    spec_from_contract(spec, runtime, &contract),
                )?,
            MaterializedAlgorithmicLens::SetBag(lens) => registry.register_frozen_with_spec(
                lens,
                contract.clone(),
                spec_from_contract(spec, runtime, &contract),
            )?,
            MaterializedAlgorithmicLens::DerivedFeature(lens) => registry
                .register_frozen_with_spec(
                    lens,
                    contract.clone(),
                    spec_from_contract(spec, runtime, &contract),
                )?,
            MaterializedAlgorithmicLens::TemporalRecency(lens) => registry
                .register_frozen_with_spec(
                    lens,
                    contract.clone(),
                    spec_from_contract(spec, runtime, &contract),
                )?,
            MaterializedAlgorithmicLens::TemporalPeriodic(lens) => registry
                .register_frozen_with_spec(
                    lens,
                    contract.clone(),
                    spec_from_contract(spec, runtime, &contract),
                )?,
            MaterializedAlgorithmicLens::TemporalPositional(lens) => registry
                .register_frozen_with_spec(
                    lens,
                    contract.clone(),
                    spec_from_contract(spec, runtime, &contract),
                )?,
        };
        slot.lens_id = lens_id;
        slot.quant = QuantPolicy::turboquant_default();
    }

    ensure_active_slots_are_registered(&template.name, &instantiated.panel, &registry)?;
    Ok(MaterializedPanelTemplate {
        template_name: instantiated.template_name,
        panel: instantiated.panel,
        registered_lenses_added: registry.lens_snapshots().len(),
        registry,
        inactive_unmaterialized_slots,
    })
}

pub fn materialize_panel_template_with_registry_lenses(
    template: &PanelTemplate,
    created_at: u64,
    registry: Registry,
) -> Result<MaterializedPanelTemplate> {
    let mut instantiated = instantiate_panel(template, created_at);
    let mut registry = registry;
    let mut inactive_unmaterialized_slots = Vec::new();

    for (slot, spec) in instantiated.panel.slots.iter_mut().zip(&template.slots) {
        if let Some(lens) = materialize_algorithmic_content_lens(template, spec, created_at)? {
            let contract = lens.contract().clone();
            let runtime = lens.runtime();
            slot.lens_id =
                register_materialized_lens(&mut registry, lens, spec, runtime, &contract)?;
            slot.quant = QuantPolicy::turboquant_default();
            continue;
        }

        if resolve_registry_content_lens(template, slot, spec, &registry)? {
            continue;
        }

        slot.state = SlotState::Parked;
        inactive_unmaterialized_slots.push(spec.name.clone());
    }

    ensure_active_slots_are_registered(&template.name, &instantiated.panel, &registry)?;
    Ok(MaterializedPanelTemplate {
        template_name: instantiated.template_name,
        panel: instantiated.panel,
        registered_lenses_added: registry.lens_snapshots().len(),
        registry,
        inactive_unmaterialized_slots,
    })
}

fn register_materialized_lens(
    registry: &mut Registry,
    lens: MaterializedAlgorithmicLens,
    spec: &PanelSlotSpec,
    runtime: LensRuntime,
    contract: &FrozenLensContract,
) -> Result<calyx_core::LensId> {
    match lens {
        MaterializedAlgorithmicLens::Algorithmic { lens, .. } => registry
            .register_frozen_with_spec(
                lens,
                contract.clone(),
                spec_from_contract(spec, runtime, contract),
            ),
        MaterializedAlgorithmicLens::ScalarField(lens) => registry.register_frozen_with_spec(
            lens,
            contract.clone(),
            spec_from_contract(spec, runtime, contract),
        ),
        MaterializedAlgorithmicLens::CategoricalOneHot(lens) => registry.register_frozen_with_spec(
            lens,
            contract.clone(),
            spec_from_contract(spec, runtime, contract),
        ),
        MaterializedAlgorithmicLens::Ordinal(lens) => registry.register_frozen_with_spec(
            lens,
            contract.clone(),
            spec_from_contract(spec, runtime, contract),
        ),
        MaterializedAlgorithmicLens::Boolean(lens) => registry.register_frozen_with_spec(
            lens,
            contract.clone(),
            spec_from_contract(spec, runtime, contract),
        ),
        MaterializedAlgorithmicLens::RecordVector(lens) => registry.register_frozen_with_spec(
            lens,
            contract.clone(),
            spec_from_contract(spec, runtime, contract),
        ),
        MaterializedAlgorithmicLens::HashedFeature(lens) => registry.register_frozen_with_spec(
            lens,
            contract.clone(),
            spec_from_contract(spec, runtime, contract),
        ),
        MaterializedAlgorithmicLens::ReferenceGraph(lens) => registry.register_frozen_with_spec(
            lens,
            contract.clone(),
            spec_from_contract(spec, runtime, contract),
        ),
        MaterializedAlgorithmicLens::SetBag(lens) => registry.register_frozen_with_spec(
            lens,
            contract.clone(),
            spec_from_contract(spec, runtime, contract),
        ),
        MaterializedAlgorithmicLens::DerivedFeature(lens) => registry.register_frozen_with_spec(
            lens,
            contract.clone(),
            spec_from_contract(spec, runtime, contract),
        ),
        MaterializedAlgorithmicLens::TemporalRecency(lens) => registry.register_frozen_with_spec(
            lens,
            contract.clone(),
            spec_from_contract(spec, runtime, contract),
        ),
        MaterializedAlgorithmicLens::TemporalPeriodic(lens) => registry.register_frozen_with_spec(
            lens,
            contract.clone(),
            spec_from_contract(spec, runtime, contract),
        ),
        MaterializedAlgorithmicLens::TemporalPositional(lens) => registry
            .register_frozen_with_spec(
                lens,
                contract.clone(),
                spec_from_contract(spec, runtime, contract),
            ),
    }
}

fn resolve_registry_content_lens(
    template: &PanelTemplate,
    slot: &mut calyx_core::Slot,
    spec: &PanelSlotSpec,
    registry: &Registry,
) -> Result<bool> {
    let PanelLensRuntime::Registry { name } = &spec.runtime else {
        return Ok(false);
    };
    if spec.retrieval_only || spec.excluded_from_dedup {
        return Ok(false);
    }
    let lens_id = registry
        .find_lens_by_name(name)
        .ok_or_else(|| panel_lens_missing(&template.name, &spec.name, name))?;
    let contract = registry
        .frozen_contract(lens_id)
        .ok_or_else(|| panel_lens_missing(&template.name, &spec.name, name))?;
    if contract.shape() != spec.output {
        return Err(CalyxError::lens_dim_mismatch(format!(
            "panel {} slot {} shape {:?} != lens {} frozen {:?}",
            template.name,
            spec.name,
            spec.output,
            name,
            contract.shape()
        )));
    }
    if contract.modality() != spec.modality {
        return Err(CalyxError::lens_dim_mismatch(format!(
            "panel {} slot {} modality {:?} != lens {} frozen {:?}",
            template.name,
            spec.name,
            spec.modality,
            name,
            contract.modality()
        )));
    }
    slot.lens_id = lens_id;
    slot.quant = registry
        .lens_spec(lens_id)
        .map_or(QuantPolicy::None, |spec| spec.quant_default);
    Ok(true)
}

fn panel_lens_missing(template: &str, slot: &str, lens: &str) -> CalyxError {
    CalyxError {
        code: crate::CALYX_PANEL_LENS_MISSING,
        message: format!(
            "panel {template} slot {slot} requires registry lens {lens}, but no frozen lens with that name is registered"
        ),
        remediation: "register the required frozen text lens in the panel registry before strict structured materialization",
    }
}

enum MaterializedAlgorithmicLens {
    Algorithmic {
        lens: AlgorithmicLens,
        kind: &'static str,
    },
    ScalarField(ScalarFieldLens),
    CategoricalOneHot(CategoricalOneHotLens),
    Ordinal(OrdinalLens),
    Boolean(BooleanLens),
    RecordVector(RecordVectorLens),
    HashedFeature(HashedFeatureLens),
    ReferenceGraph(ReferenceGraphLens),
    SetBag(SetBagLens),
    DerivedFeature(DerivedFeatureLens),
    TemporalRecency(E2RecencyLens),
    TemporalPeriodic(E3PeriodicLens),
    TemporalPositional(E4PositionalLens),
}

impl MaterializedAlgorithmicLens {
    fn contract(&self) -> &FrozenLensContract {
        match self {
            Self::Algorithmic { lens, .. } => lens.contract(),
            Self::ScalarField(lens) => lens.contract(),
            Self::CategoricalOneHot(lens) => lens.contract(),
            Self::Ordinal(lens) => lens.contract(),
            Self::Boolean(lens) => lens.contract(),
            Self::RecordVector(lens) => lens.contract(),
            Self::HashedFeature(lens) => lens.contract(),
            Self::ReferenceGraph(lens) => lens.contract(),
            Self::SetBag(lens) => lens.contract(),
            Self::DerivedFeature(lens) => lens.contract(),
            Self::TemporalRecency(lens) => lens.contract(),
            Self::TemporalPeriodic(lens) => lens.contract(),
            Self::TemporalPositional(lens) => lens.contract(),
        }
    }

    fn runtime(&self) -> LensRuntime {
        match self {
            Self::Algorithmic { kind, .. } => LensRuntime::Algorithmic {
                kind: (*kind).to_string(),
            },
            Self::ScalarField(lens) => LensRuntime::StructuredScalarField {
                field: lens.field().to_string(),
                normalization: lens.normalization().clone(),
            },
            Self::CategoricalOneHot(lens) => LensRuntime::StructuredCategoricalOneHot {
                field: lens.field().to_string(),
                buckets: lens.buckets().to_vec(),
            },
            Self::Ordinal(lens) => LensRuntime::StructuredOrdinal {
                field: lens.field().to_string(),
                levels: lens.levels().to_vec(),
            },
            Self::Boolean(lens) => LensRuntime::StructuredBoolean {
                field: lens.field().to_string(),
            },
            Self::RecordVector(lens) => LensRuntime::StructuredRecordVector {
                fields: lens.fields().to_vec(),
            },
            Self::HashedFeature(lens) => LensRuntime::StructuredHashedFeature {
                field: lens.field().to_string(),
                dim: lens.dim(),
                salt: lens.salt().to_string(),
            },
            Self::ReferenceGraph(lens) => LensRuntime::StructuredReferenceGraph {
                entity_field: lens.entity_field().to_string(),
                relation_fields: lens.relation_fields().to_vec(),
                edges: lens.edges().to_vec(),
            },
            Self::SetBag(lens) => LensRuntime::StructuredSetBag {
                fields: lens.fields().to_vec(),
                vocabulary: lens.vocabulary().to_vec(),
                separator: lens.separator().to_string(),
            },
            Self::DerivedFeature(lens) => LensRuntime::StructuredDerivedFeature {
                formula: lens.formula().clone(),
            },
            Self::TemporalRecency(lens) => LensRuntime::StructuredTemporalRecency {
                config: lens.config(),
            },
            Self::TemporalPeriodic(lens) => LensRuntime::StructuredTemporalPeriodic {
                config: lens.config(),
            },
            Self::TemporalPositional(lens) => LensRuntime::StructuredTemporalPositional {
                config: lens.config(),
            },
        }
    }
}

fn materialize_algorithmic_content_lens(
    template: &PanelTemplate,
    spec: &PanelSlotSpec,
    created_at: u64,
) -> Result<Option<MaterializedAlgorithmicLens>> {
    let PanelLensRuntime::Algorithmic { lens } = &spec.runtime else {
        return Ok(None);
    };
    if spec.retrieval_only || spec.excluded_from_dedup {
        let materialized = match lens {
            AlgorithmicPanelLens::TemporalRecent => {
                MaterializedAlgorithmicLens::TemporalRecency(E2RecencyLens::with_name(
                    &spec.name,
                    E2RecencyConfig {
                        decay: DecayFunction::Exponential {
                            half_life_secs: 86_400,
                        },
                        reference_time: reference_time_secs(created_at)?,
                    },
                ))
            }
            AlgorithmicPanelLens::TemporalPeriodic => {
                MaterializedAlgorithmicLens::TemporalPeriodic(E3PeriodicLens::with_name(
                    &spec.name,
                    E3PeriodicConfig {
                        options: PeriodicOptions {
                            target_hour: None,
                            target_day_of_week: None,
                            use_now: true,
                        },
                        reference_time: reference_time_secs(created_at)?,
                    },
                ))
            }
            AlgorithmicPanelLens::TemporalPositional => {
                MaterializedAlgorithmicLens::TemporalPositional(E4PositionalLens::with_name(
                    &spec.name,
                    E4PositionalConfig {
                        options: SequenceOptions::default(),
                    },
                ))
            }
            _ => return Ok(None),
        };
        ensure_materialized_lens_matches_slot(template, spec, &materialized)?;
        return Ok(Some(materialized));
    }
    let materialized = match lens {
        AlgorithmicPanelLens::ByteFeatures => MaterializedAlgorithmicLens::Algorithmic {
            lens: AlgorithmicLens::byte_features(&spec.name, spec.modality),
            kind: "byte-features",
        },
        AlgorithmicPanelLens::AstStyle => MaterializedAlgorithmicLens::Algorithmic {
            lens: AlgorithmicLens::ast_style(&spec.name, spec.modality),
            kind: "ast-style",
        },
        AlgorithmicPanelLens::SparseKeywords => MaterializedAlgorithmicLens::Algorithmic {
            lens: AlgorithmicLens::sparse_keywords(
                &spec.name,
                spec.modality,
                sparse_dim(spec.output)?,
            ),
            kind: "sparse-keywords",
        },
        AlgorithmicPanelLens::Scalar => MaterializedAlgorithmicLens::Algorithmic {
            lens: AlgorithmicLens::scalar(&spec.name, spec.modality),
            kind: "scalar",
        },
        AlgorithmicPanelLens::ScalarField {
            field,
            normalization,
        } => MaterializedAlgorithmicLens::ScalarField(ScalarFieldLens::new(
            &spec.name,
            field.clone(),
            normalization.clone(),
        )?),
        AlgorithmicPanelLens::CategoricalOneHot { field, buckets } => {
            MaterializedAlgorithmicLens::CategoricalOneHot(CategoricalOneHotLens::new(
                &spec.name,
                field.clone(),
                buckets.clone(),
            )?)
        }
        AlgorithmicPanelLens::Ordinal { field, levels } => MaterializedAlgorithmicLens::Ordinal(
            OrdinalLens::new(&spec.name, field.clone(), levels.clone())?,
        ),
        AlgorithmicPanelLens::Boolean { field } => {
            MaterializedAlgorithmicLens::Boolean(BooleanLens::new(&spec.name, field.clone())?)
        }
        AlgorithmicPanelLens::RecordVector { fields } => MaterializedAlgorithmicLens::RecordVector(
            RecordVectorLens::new(&spec.name, fields.clone())?,
        ),
        AlgorithmicPanelLens::HashedFeature { field, dim, salt } => {
            MaterializedAlgorithmicLens::HashedFeature(HashedFeatureLens::new(
                &spec.name,
                field.clone(),
                *dim,
                salt.clone(),
            )?)
        }
        AlgorithmicPanelLens::ReferenceGraph {
            entity_field,
            relation_fields,
            edges,
        } => MaterializedAlgorithmicLens::ReferenceGraph(ReferenceGraphLens::new(
            &spec.name,
            entity_field.clone(),
            relation_fields.clone(),
            edges.clone(),
        )?),
        AlgorithmicPanelLens::SetBag {
            fields,
            vocabulary,
            separator,
        } => MaterializedAlgorithmicLens::SetBag(SetBagLens::new(
            &spec.name,
            fields.clone(),
            vocabulary.clone(),
            separator.clone(),
        )?),
        AlgorithmicPanelLens::DerivedFeature { formula } => {
            MaterializedAlgorithmicLens::DerivedFeature(DerivedFeatureLens::new(
                &spec.name,
                formula.clone(),
            )?)
        }
        AlgorithmicPanelLens::TemporalRecent
        | AlgorithmicPanelLens::TemporalPeriodic
        | AlgorithmicPanelLens::TemporalPositional => {
            return Err(CalyxError::lens_frozen_violation(format!(
                "panel {} content slot {} uses temporal sidecar runtime {:?}",
                template.name, spec.name, lens
            )));
        }
    };
    ensure_materialized_lens_matches_slot(template, spec, &materialized)?;
    Ok(Some(materialized))
}

fn ensure_materialized_lens_matches_slot(
    template: &PanelTemplate,
    spec: &PanelSlotSpec,
    materialized: &MaterializedAlgorithmicLens,
) -> Result<()> {
    match materialized {
        MaterializedAlgorithmicLens::Algorithmic { lens, .. } => {
            ensure_lens_matches_slot(template, spec, lens)
        }
        MaterializedAlgorithmicLens::ScalarField(lens) => {
            ensure_lens_matches_slot(template, spec, lens)
        }
        MaterializedAlgorithmicLens::CategoricalOneHot(lens) => {
            ensure_lens_matches_slot(template, spec, lens)
        }
        MaterializedAlgorithmicLens::Ordinal(lens) => {
            ensure_lens_matches_slot(template, spec, lens)
        }
        MaterializedAlgorithmicLens::Boolean(lens) => {
            ensure_lens_matches_slot(template, spec, lens)
        }
        MaterializedAlgorithmicLens::RecordVector(lens) => {
            ensure_lens_matches_slot(template, spec, lens)
        }
        MaterializedAlgorithmicLens::HashedFeature(lens) => {
            ensure_lens_matches_slot(template, spec, lens)
        }
        MaterializedAlgorithmicLens::ReferenceGraph(lens) => {
            ensure_lens_matches_slot(template, spec, lens)
        }
        MaterializedAlgorithmicLens::SetBag(lens) => ensure_lens_matches_slot(template, spec, lens),
        MaterializedAlgorithmicLens::DerivedFeature(lens) => {
            ensure_lens_matches_slot(template, spec, lens)
        }
        MaterializedAlgorithmicLens::TemporalRecency(lens) => {
            ensure_lens_matches_slot(template, spec, lens)
        }
        MaterializedAlgorithmicLens::TemporalPeriodic(lens) => {
            ensure_lens_matches_slot(template, spec, lens)
        }
        MaterializedAlgorithmicLens::TemporalPositional(lens) => {
            ensure_lens_matches_slot(template, spec, lens)
        }
    }
}

fn reference_time_secs(created_at: u64) -> Result<i64> {
    i64::try_from(created_at).map_err(|_| {
        CalyxError::lens_frozen_violation(
            "temporal sidecar panel created_at must fit in i64 Unix seconds",
        )
    })
}

fn ensure_lens_matches_slot(
    template: &PanelTemplate,
    spec: &PanelSlotSpec,
    lens: &dyn Lens,
) -> Result<()> {
    if lens.shape() != spec.output {
        return Err(CalyxError::lens_dim_mismatch(format!(
            "panel {} slot {} declares shape {:?}, but materialized lens {} emits {:?}",
            template.name,
            spec.name,
            spec.output,
            lens.id(),
            lens.shape()
        )));
    }
    if lens.modality() != spec.modality {
        return Err(CalyxError::lens_dim_mismatch(format!(
            "panel {} slot {} declares modality {:?}, but materialized lens {} accepts {:?}",
            template.name,
            spec.name,
            spec.modality,
            lens.id(),
            lens.modality()
        )));
    }
    Ok(())
}

fn ensure_active_slots_are_registered(
    template: &str,
    panel: &Panel,
    registry: &Registry,
) -> Result<()> {
    let missing = panel
        .slots
        .iter()
        .filter(|slot| slot.state == SlotState::Active && !registry.contains(slot.lens_id))
        .map(|slot| {
            format!(
                "slot={} key={} lens={}",
                slot.slot_id.get(),
                slot.slot_key.key(),
                slot.lens_id
            )
        })
        .collect::<Vec<_>>();
    if missing.is_empty() {
        return Ok(());
    }
    Err(CalyxError {
        code: crate::CALYX_PANEL_LENS_MISSING,
        message: format!(
            "built-in panel {template} has active slots without materialized registry entries: [{}]",
            missing.join("; ")
        ),
        remediation: "materialize local built-in lenses or park slots that require an external registry source before persisting the vault panel",
    })
}

fn spec_from_contract(
    spec: &PanelSlotSpec,
    runtime: LensRuntime,
    contract: &FrozenLensContract,
) -> LensSpec {
    LensSpec {
        name: spec.name.clone(),
        runtime,
        output: contract.shape(),
        modality: contract.modality(),
        weights_sha256: contract.weights_sha256(),
        corpus_hash: contract.corpus_hash(),
        norm_policy: contract.norm_policy(),
        max_batch: None,
        axis: Some(spec.name.clone()),
        asymmetry: spec.asymmetry,
        quant_default: QuantPolicy::turboquant_default(),
        truncate_dim: None,
        recall_delta: default_recall_delta(),
        retrieval_only: spec.retrieval_only,
        excluded_from_dedup: spec.excluded_from_dedup,
    }
}

fn sparse_dim(shape: SlotShape) -> Result<u32> {
    match shape {
        SlotShape::Sparse(dim) => Ok(dim),
        other => Err(CalyxError::lens_dim_mismatch(format!(
            "sparse keyword panel lens requires sparse output, got {other:?}"
        ))),
    }
}
