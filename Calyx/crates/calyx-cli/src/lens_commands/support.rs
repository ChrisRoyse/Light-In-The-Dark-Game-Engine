use std::sync::Arc;

use calyx_core::{CalyxError, Lens, LensId, Modality, Result, SlotShape, SlotVector};
use calyx_registry::{
    AlgorithmicLens, BooleanLens, CandleLens, CategoricalOneHotLens,
    CommissionedEntityEmbeddingLens, DerivedFeatureLens, E2RecencyLens, E3PeriodicLens,
    E4PositionalLens, FastembedBgem3Lens, FastembedQwen3Lens, FastembedRerankerLens,
    FastembedSparseLens, FrozenLensContract, HashedFeatureLens, LensRuntime, LensSpec,
    MultimodalAdapterLens, NormPolicy, OnnxColbertLens, OnnxLens, OrdinalLens, RecordVectorLens,
    ReferenceGraphLens, Registry, ScalarFieldLens, SetBagLens, StaticLookupLens, TeiHttpLens,
};

use crate::error::{CliError, CliResult};

pub(crate) struct PreparedRuntimeLens {
    pub(crate) lens: Arc<dyn Lens>,
    pub(crate) contract: FrozenLensContract,
    pub(crate) spec: LensSpec,
}

pub(crate) fn runtime_name(runtime: &LensRuntime) -> &'static str {
    match runtime {
        LensRuntime::Algorithmic { .. } => "algorithmic",
        LensRuntime::StructuredScalarField { .. } => "structured_scalar_field",
        LensRuntime::StructuredCategoricalOneHot { .. } => "structured_categorical_one_hot",
        LensRuntime::StructuredOrdinal { .. } => "structured_ordinal",
        LensRuntime::StructuredBoolean { .. } => "structured_boolean",
        LensRuntime::StructuredRecordVector { .. } => "structured_record_vector",
        LensRuntime::StructuredHashedFeature { .. } => "structured_hashed_feature",
        LensRuntime::StructuredReferenceGraph { .. } => "structured_reference_graph",
        LensRuntime::StructuredSetBag { .. } => "structured_set_bag",
        LensRuntime::StructuredDerivedFeature { .. } => "structured_derived_feature",
        LensRuntime::StructuredTemporalRecency { .. } => "structured_temporal_recency",
        LensRuntime::StructuredTemporalPeriodic { .. } => "structured_temporal_periodic",
        LensRuntime::StructuredTemporalPositional { .. } => "structured_temporal_positional",
        LensRuntime::TeiHttp { .. } => "tei_http",
        LensRuntime::CandleLocal { .. } => "candle_local",
        LensRuntime::Onnx { .. } => "onnx",
        LensRuntime::OnnxColbert { .. } => "onnx_colbert",
        LensRuntime::FastembedSparse { .. } => "fastembed_sparse",
        LensRuntime::FastembedBgem3 { .. } => "fastembed_bgem3",
        LensRuntime::FastembedReranker { .. } => "fastembed_reranker",
        LensRuntime::FastembedQwen3 { .. } => "fastembed_qwen3",
        LensRuntime::StaticLookup { .. } => "static_lookup",
        LensRuntime::CommissionedEntityEmbedding { .. } => "commissioned_entity_embedding",
        LensRuntime::MultimodalAdapter { .. } => "multimodal_adapter",
        LensRuntime::ExternalCmd { .. } => "external_cmd",
    }
}

pub(crate) fn register_manifest_runtime(registry: &mut Registry, spec: LensSpec) -> Result<LensId> {
    register_prepared_manifest_runtime(registry, prepare_manifest_runtime(spec)?)
}

pub(crate) fn register_prepared_manifest_runtime(
    registry: &mut Registry,
    prepared: PreparedRuntimeLens,
) -> Result<LensId> {
    registry.register_frozen_arc_with_spec(prepared.lens, prepared.contract, prepared.spec)
}

pub(crate) fn prepare_manifest_runtime(spec: LensSpec) -> Result<PreparedRuntimeLens> {
    match &spec.runtime {
        LensRuntime::Onnx { .. } => {
            let lens = OnnxLens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            let runtime_spec = registered_runtime_spec(spec, lens.lens_spec());
            Ok(prepared(lens, contract, runtime_spec))
        }
        LensRuntime::OnnxColbert { .. } => {
            let lens = OnnxColbertLens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            let runtime_spec = registered_runtime_spec(spec, lens.lens_spec());
            Ok(prepared(lens, contract, runtime_spec))
        }
        LensRuntime::FastembedSparse { .. } => {
            let lens = FastembedSparseLens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            let runtime_spec = registered_runtime_spec(spec, lens.lens_spec());
            Ok(prepared(lens, contract, runtime_spec))
        }
        LensRuntime::FastembedBgem3 { .. } => {
            let lens = FastembedBgem3Lens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            let runtime_spec = registered_runtime_spec(spec, lens.lens_spec());
            Ok(prepared(lens, contract, runtime_spec))
        }
        LensRuntime::FastembedReranker { .. } => {
            let lens = FastembedRerankerLens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            let runtime_spec = registered_runtime_spec(spec, lens.lens_spec());
            Ok(prepared(lens, contract, runtime_spec))
        }
        LensRuntime::FastembedQwen3 { .. } => {
            let lens = FastembedQwen3Lens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            let runtime_spec = registered_runtime_spec(spec, lens.lens_spec());
            Ok(prepared(lens, contract, runtime_spec))
        }
        LensRuntime::CandleLocal { .. } => {
            let lens = CandleLens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            let runtime_spec = registered_runtime_spec(spec, lens.lens_spec());
            Ok(prepared(lens, contract, runtime_spec))
        }
        LensRuntime::StaticLookup { .. } => {
            let lens = StaticLookupLens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            let runtime_spec = registered_runtime_spec(spec, lens.lens_spec());
            Ok(prepared(lens, contract, runtime_spec))
        }
        LensRuntime::CommissionedEntityEmbedding { .. } => {
            let lens = CommissionedEntityEmbeddingLens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            let runtime_spec = registered_runtime_spec(spec, lens.lens_spec().clone());
            Ok(prepared(lens, contract, runtime_spec))
        }
        LensRuntime::MultimodalAdapter { .. } => {
            let lens = MultimodalAdapterLens::from_lens_spec(&spec)?;
            let contract = lens.contract();
            let runtime_spec = registered_runtime_spec(spec, lens.lens_spec());
            Ok(prepared(lens, contract, runtime_spec))
        }
        LensRuntime::TeiHttp { endpoint } => {
            let lens = TeiHttpLens::new(&spec.name, endpoint, spec.modality, dim(spec.output));
            let contract =
                FrozenLensContract::tei_http(&spec.name, endpoint, spec.modality, dim(spec.output));
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::Algorithmic { kind } => {
            let lens = algorithmic_lens(&spec.name, spec.modality, kind, spec.output)?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::StructuredScalarField {
            field,
            normalization,
        } => {
            let lens = ScalarFieldLens::new(&spec.name, field.clone(), normalization.clone())?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::StructuredCategoricalOneHot { field, buckets } => {
            let lens = CategoricalOneHotLens::new(&spec.name, field.clone(), buckets.clone())?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::StructuredOrdinal { field, levels } => {
            let lens = OrdinalLens::new(&spec.name, field.clone(), levels.clone())?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::StructuredBoolean { field } => {
            let lens = BooleanLens::new(&spec.name, field.clone())?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::StructuredRecordVector { fields } => {
            let lens = RecordVectorLens::new(&spec.name, fields.clone())?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::StructuredHashedFeature { field, dim, salt } => {
            let lens = HashedFeatureLens::new(&spec.name, field.clone(), *dim, salt.clone())?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::StructuredReferenceGraph {
            entity_field,
            relation_fields,
            edges,
        } => {
            let lens = ReferenceGraphLens::new(
                &spec.name,
                entity_field.clone(),
                relation_fields.clone(),
                edges.clone(),
            )?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::StructuredSetBag {
            fields,
            vocabulary,
            separator,
        } => {
            let lens = SetBagLens::new(
                &spec.name,
                fields.clone(),
                vocabulary.clone(),
                separator.clone(),
            )?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::StructuredDerivedFeature { formula } => {
            let lens = DerivedFeatureLens::new(&spec.name, formula.clone())?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::StructuredTemporalRecency { config } => {
            let lens = E2RecencyLens::with_name(&spec.name, *config);
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::StructuredTemporalPeriodic { config } => {
            let lens = E3PeriodicLens::with_name(&spec.name, *config);
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::StructuredTemporalPositional { config } => {
            let lens = E4PositionalLens::with_name(&spec.name, *config);
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::ExternalCmd { .. } => Err(CalyxError::lens_unreachable(
            "manifest runtime registration does not load external-cmd lenses",
        )),
    }
}

fn registered_runtime_spec(manifest_spec: LensSpec, runtime_spec: LensSpec) -> LensSpec {
    LensSpec {
        name: runtime_spec.name,
        runtime: runtime_spec.runtime,
        output: runtime_spec.output,
        modality: runtime_spec.modality,
        weights_sha256: runtime_spec.weights_sha256,
        corpus_hash: runtime_spec.corpus_hash,
        norm_policy: runtime_spec.norm_policy,
        max_batch: runtime_spec.max_batch.or(manifest_spec.max_batch),
        axis: runtime_spec.axis.or(manifest_spec.axis),
        asymmetry: manifest_spec.asymmetry,
        quant_default: manifest_spec.quant_default,
        truncate_dim: manifest_spec.truncate_dim,
        recall_delta: manifest_spec.recall_delta,
        retrieval_only: manifest_spec.retrieval_only,
        excluded_from_dedup: manifest_spec.excluded_from_dedup,
    }
}

fn prepared<L>(lens: L, contract: FrozenLensContract, spec: LensSpec) -> PreparedRuntimeLens
where
    L: Lens + 'static,
{
    PreparedRuntimeLens {
        lens: Arc::new(lens),
        contract,
        spec,
    }
}

pub(crate) fn dim(shape: SlotShape) -> u32 {
    match shape {
        SlotShape::Dense(dim) | SlotShape::Sparse(dim) => dim,
        SlotShape::Multi { token_dim } => token_dim,
    }
}

fn algorithmic_lens(
    name: &str,
    modality: Modality,
    kind: &str,
    shape: SlotShape,
) -> Result<AlgorithmicLens> {
    let lens = match kind {
        "byte" | "byte-features" => AlgorithmicLens::byte_features(name, modality),
        "scalar" => AlgorithmicLens::scalar(name, modality),
        "ast-style" => AlgorithmicLens::ast_style(name, modality),
        "gdelt-cameo" | "gdelt_cameo" => AlgorithmicLens::gdelt_cameo(name, modality),
        "gdelt-actor-geo" | "gdelt_actor_geo" => {
            AlgorithmicLens::gdelt_actor_geo(name, modality, dim(shape))
        }
        "sparse" | "sparse-keywords" => {
            AlgorithmicLens::sparse_keywords(name, modality, dim(shape))
        }
        "token-hash" | "multi-hash" => AlgorithmicLens::token_hash(name, modality, dim(shape)),
        other => {
            return Err(CalyxError::lens_unreachable(format!(
                "manifest runtime registration does not support algorithmic kind {other}"
            )));
        }
    };
    Ok(lens)
}

pub(crate) fn hex_from_bytes(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn slot_norm(vector: &SlotVector) -> f32 {
    match vector {
        SlotVector::Dense { data, .. } => {
            data.iter().map(|value| value * value).sum::<f32>().sqrt()
        }
        SlotVector::Sparse { entries, .. } => entries
            .iter()
            .map(|entry| entry.val * entry.val)
            .sum::<f32>()
            .sqrt(),
        SlotVector::Multi { tokens, .. } => tokens
            .iter()
            .flat_map(|token| token.iter())
            .map(|value| value * value)
            .sum::<f32>()
            .sqrt(),
        SlotVector::Absent { .. } => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use calyx_core::{Asymmetry, QuantPolicy, SlotId};

    use super::*;

    #[test]
    fn registered_runtime_spec_preserves_manifest_policy_metadata() {
        let manifest_spec = LensSpec {
            name: "manifest".to_string(),
            runtime: LensRuntime::Onnx {
                model_id: "manifest-model".to_string(),
                files: vec![PathBuf::from("manifest.onnx")],
            },
            output: SlotShape::Dense(384),
            modality: Modality::Text,
            weights_sha256: [0x11; 32],
            corpus_hash: [0x22; 32],
            norm_policy: NormPolicy::Finite,
            max_batch: Some(7),
            axis: Some("manifest-axis".to_string()),
            asymmetry: Asymmetry::Dual {
                a: SlotId(1),
                b: SlotId(2),
            },
            quant_default: QuantPolicy::Float8,
            truncate_dim: Some(256),
            recall_delta: 0.07,
            retrieval_only: true,
            excluded_from_dedup: true,
        };
        let runtime_spec = LensSpec {
            name: "runtime".to_string(),
            runtime: LensRuntime::Onnx {
                model_id: "runtime-model".to_string(),
                files: vec![PathBuf::from("runtime.onnx")],
            },
            output: SlotShape::Dense(768),
            modality: Modality::Text,
            weights_sha256: [0x33; 32],
            corpus_hash: [0x44; 32],
            norm_policy: NormPolicy::unit(),
            max_batch: Some(11),
            axis: None,
            asymmetry: Asymmetry::None,
            quant_default: QuantPolicy::turboquant_default(),
            truncate_dim: None,
            recall_delta: 0.02,
            retrieval_only: false,
            excluded_from_dedup: false,
        };

        let registered = registered_runtime_spec(manifest_spec, runtime_spec);

        assert_eq!(registered.name, "runtime");
        assert_eq!(registered.output, SlotShape::Dense(768));
        assert_eq!(registered.weights_sha256, [0x33; 32]);
        assert_eq!(registered.corpus_hash, [0x44; 32]);
        assert_eq!(registered.norm_policy, NormPolicy::unit());
        assert_eq!(registered.max_batch, Some(11));
        assert_eq!(registered.axis.as_deref(), Some("manifest-axis"));
        assert!(matches!(registered.asymmetry, Asymmetry::Dual { .. }));
        assert_eq!(registered.quant_default, QuantPolicy::Float8);
        assert_eq!(registered.truncate_dim, Some(256));
        assert_eq!(registered.recall_delta, 0.07);
        assert!(registered.retrieval_only);
        assert!(registered.excluded_from_dedup);
        assert!(matches!(
            registered.runtime,
            LensRuntime::Onnx { ref model_id, ref files }
                if model_id == "runtime-model" && files == &vec![PathBuf::from("runtime.onnx")]
        ));
    }
}

pub(crate) fn slot_prefix(vector: &SlotVector, limit: usize) -> Vec<f32> {
    match vector {
        SlotVector::Dense { data, .. } => data.iter().take(limit).copied().collect(),
        SlotVector::Sparse { dim, entries } => {
            let mut values = vec![0.0; (*dim as usize).min(limit)];
            for entry in entries {
                if let Some(value) = values.get_mut(entry.idx as usize) {
                    *value = entry.val;
                }
            }
            values
        }
        SlotVector::Multi { tokens, .. } => tokens
            .first()
            .map(|token| token.iter().take(limit).copied().collect())
            .unwrap_or_default(),
        SlotVector::Absent { .. } => Vec::new(),
    }
}

pub(crate) fn validate_vector_contract(
    vector: &SlotVector,
    expected_shape: SlotShape,
    norm_policy: NormPolicy,
) -> CliResult<()> {
    validate_vector_shape(vector, expected_shape)?;
    if has_non_finite(vector) {
        return Err(CliError::from(CalyxError::lens_numerical_invariant(
            "lens explain received NaN or Inf from runtime",
        )));
    }
    let norm = slot_norm(vector);
    match norm_policy {
        NormPolicy::L2 { tolerance } | NormPolicy::Unit { tolerance } => {
            ensure_norm_close(norm, 1.0, tolerance)
        }
        NormPolicy::DeclaredByModel {
            declared_norm,
            tolerance,
        } => ensure_norm_close(norm, declared_norm, tolerance),
        NormPolicy::None | NormPolicy::Finite => Ok(()),
    }
}

fn validate_vector_shape(vector: &SlotVector, expected_shape: SlotShape) -> CliResult {
    match (vector, expected_shape) {
        (SlotVector::Dense { dim, data }, SlotShape::Dense(expected)) => {
            if *dim == expected && data.len() == expected as usize {
                return Ok(());
            }
            Err(CalyxError::lens_dim_mismatch(format!(
                "lens explain dense dim {dim} len {} != declared {expected}",
                data.len()
            )))?
        }
        (SlotVector::Sparse { dim, .. }, SlotShape::Sparse(expected)) if *dim == expected => Ok(()),
        (
            SlotVector::Multi { token_dim, .. },
            SlotShape::Multi {
                token_dim: expected,
            },
        ) if *token_dim == expected => Ok(()),
        (SlotVector::Absent { .. }, _) => Err(CalyxError::lens_dim_mismatch(
            "lens explain runtime returned an absent vector",
        ))?,
        (_, expected) => Err(CalyxError::lens_dim_mismatch(format!(
            "lens explain vector shape does not match declared {expected:?}"
        )))?,
    }
}

fn has_non_finite(vector: &SlotVector) -> bool {
    match vector {
        SlotVector::Dense { data, .. } => data.iter().any(|value| !value.is_finite()),
        SlotVector::Sparse { entries, .. } => entries.iter().any(|entry| !entry.val.is_finite()),
        SlotVector::Multi { tokens, .. } => tokens
            .iter()
            .flat_map(|token| token.iter())
            .any(|value| !value.is_finite()),
        SlotVector::Absent { .. } => false,
    }
}

fn ensure_norm_close(actual: f32, expected: f32, tolerance: f32) -> CliResult {
    if actual.is_finite()
        && expected.is_finite()
        && tolerance.is_finite()
        && (actual - expected).abs() <= tolerance
    {
        return Ok(());
    }
    Err(CliError::from(CalyxError::lens_numerical_invariant(
        format!("lens explain norm {actual} outside expected {expected} +/- {tolerance}"),
    )))
}
