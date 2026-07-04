use calyx_core::{CalyxError, Lens, Modality, Placement};
use calyx_registry::{
    AlgorithmicLens, BooleanLens, CandleLens, CategoricalOneHotLens,
    CommissionedEntityEmbeddingLens, DerivedFeatureLens, E2RecencyLens, E3PeriodicLens,
    E4PositionalLens, FastembedBgem3Lens, FastembedBgem3Output, FastembedQwen3Lens,
    FastembedRerankerLens, FastembedSparseLens, HashedFeatureLens, LensRuntime, LensSpec,
    MultimodalAdapterLens, OnnxColbertLens, OnnxLens, OrdinalLens, RecordVectorLens,
    ReferenceGraphLens, ScalarFieldLens, SetBagLens, StaticLookupLens, TeiHttpLens,
};

use super::super::support::dim;

pub(super) struct RuntimeLens {
    pub(super) lens: Box<dyn Lens>,
    pub(super) detail: String,
    pub(super) provider: String,
    pub(super) placement: Placement,
    pub(super) native_batching: bool,
    pub(super) max_batch: Option<usize>,
    pub(super) proof: String,
    pub(super) gpu_process_required: bool,
}

pub(super) fn runtime_lens(spec: &LensSpec) -> Result<RuntimeLens, CalyxError> {
    match &spec.runtime {
        LensRuntime::Onnx { .. } => {
            let lens = OnnxLens::from_lens_spec(spec)?;
            let provider = lens.provider_policy().to_string();
            let detail = format!("{};{}", lens.runtime_name(), provider);
            Ok(RuntimeLens {
                lens: Box::new(lens),
                detail,
                provider: provider.clone(),
                placement: Placement::Gpu,
                native_batching: true,
                max_batch: spec.max_batch,
                proof: format!("ort_cuda_provider_registered:{provider}"),
                gpu_process_required: true,
            })
        }
        LensRuntime::OnnxColbert { .. } => {
            let lens = OnnxColbertLens::from_lens_spec(spec)?;
            let provider = lens.provider_policy().to_string();
            let detail = format!("onnx_colbert;{provider}");
            Ok(RuntimeLens {
                lens: Box::new(lens),
                detail,
                provider: provider.clone(),
                placement: Placement::Gpu,
                native_batching: true,
                max_batch: spec.max_batch,
                proof: format!("ort_cuda_provider_registered:{provider}"),
                gpu_process_required: true,
            })
        }
        LensRuntime::FastembedSparse { .. } => {
            let lens = FastembedSparseLens::from_lens_spec(spec)?;
            let provider = lens.provider_policy().to_string();
            Ok(RuntimeLens {
                lens: Box::new(lens),
                detail: format!("fastembed_sparse;{provider}"),
                provider: provider.clone(),
                placement: Placement::Gpu,
                native_batching: true,
                max_batch: spec.max_batch,
                proof: format!("ort_cuda_provider_registered:{provider}"),
                gpu_process_required: true,
            })
        }
        LensRuntime::FastembedBgem3 { .. } => {
            let lens = FastembedBgem3Lens::from_lens_spec(spec)?;
            let provider = lens.provider_policy().to_string();
            let detail = format!("{};{provider}", lens.runtime_name());
            Ok(RuntimeLens {
                lens: Box::new(lens),
                detail,
                provider: provider.clone(),
                placement: Placement::Gpu,
                native_batching: true,
                max_batch: spec.max_batch,
                proof: format!("ort_cuda_provider_registered:{provider}"),
                gpu_process_required: true,
            })
        }
        LensRuntime::FastembedReranker { .. } => {
            let lens = FastembedRerankerLens::from_lens_spec(spec)?;
            let provider = lens.provider_policy().to_string();
            Ok(RuntimeLens {
                lens: Box::new(lens),
                detail: format!("fastembed_reranker;{provider}"),
                provider: provider.clone(),
                placement: Placement::Gpu,
                native_batching: false,
                max_batch: Some(1),
                proof: format!("ort_cuda_provider_registered:{provider}"),
                gpu_process_required: true,
            })
        }
        LensRuntime::FastembedQwen3 { .. } => {
            let lens = FastembedQwen3Lens::from_lens_spec(spec)?;
            let provider = lens.device_policy().as_str().to_string();
            let detail = format!(
                "fastembed_qwen3;{};max_tokens={}",
                lens.precision().as_str(),
                lens.max_tokens()
            );
            Ok(RuntimeLens {
                lens: Box::new(lens),
                detail,
                provider: provider.clone(),
                placement: Placement::Gpu,
                native_batching: true,
                max_batch: spec.max_batch,
                proof: format!("candle_device_initialized:{provider}"),
                gpu_process_required: true,
            })
        }
        LensRuntime::CandleLocal { .. } => {
            let lens = CandleLens::from_lens_spec(spec)?;
            let provider = lens.device_policy().as_str().to_string();
            let detail = format!("candle_local;{};{}", provider, lens.precision().as_str());
            Ok(RuntimeLens {
                lens: Box::new(lens),
                detail,
                provider: provider.clone(),
                placement: Placement::Gpu,
                native_batching: false,
                max_batch: Some(1),
                proof: format!("candle_device_initialized:{provider}"),
                gpu_process_required: true,
            })
        }
        LensRuntime::TeiHttp { endpoint } => {
            let lens = TeiHttpLens::new(&spec.name, endpoint, spec.modality, dim(spec.output));
            Ok(RuntimeLens {
                lens: Box::new(lens),
                detail: endpoint.clone(),
                provider: "resident_tei_gpu_service".to_string(),
                placement: Placement::Gpu,
                native_batching: true,
                max_batch: spec.max_batch.or(Some(32)),
                proof: format!("tei_endpoint_vector_contract:{endpoint}"),
                gpu_process_required: false,
            })
        }
        LensRuntime::StaticLookup { .. } => {
            let lens = StaticLookupLens::from_lens_spec(spec)?;
            Ok(cpu_runtime(lens, "static_lookup_mmap;cpu_explicit"))
        }
        LensRuntime::CommissionedEntityEmbedding { .. } => {
            let lens = CommissionedEntityEmbeddingLens::from_lens_spec(spec)?;
            Ok(cpu_runtime(
                lens,
                "commissioned_entity_embedding;cpu_explicit",
            ))
        }
        LensRuntime::Algorithmic { kind } => {
            let lens = algorithmic_lens(spec, kind)?;
            Ok(cpu_runtime(
                lens,
                format!("algorithmic:{kind};cpu_explicit"),
            ))
        }
        LensRuntime::StructuredScalarField {
            field,
            normalization,
        } => {
            let lens = ScalarFieldLens::new(&spec.name, field.clone(), normalization.clone())?;
            Ok(cpu_runtime(
                lens,
                format!("structured_scalar_field:{field};cpu_explicit"),
            ))
        }
        LensRuntime::StructuredCategoricalOneHot { field, buckets } => {
            let lens = CategoricalOneHotLens::new(&spec.name, field.clone(), buckets.clone())?;
            Ok(cpu_runtime(
                lens,
                format!("structured_categorical_one_hot:{field};cpu_explicit"),
            ))
        }
        LensRuntime::StructuredOrdinal { field, levels } => {
            let lens = OrdinalLens::new(&spec.name, field.clone(), levels.clone())?;
            Ok(cpu_runtime(
                lens,
                format!("structured_ordinal:{field};cpu_explicit"),
            ))
        }
        LensRuntime::StructuredBoolean { field } => {
            let lens = BooleanLens::new(&spec.name, field.clone())?;
            Ok(cpu_runtime(
                lens,
                format!("structured_boolean:{field};cpu_explicit"),
            ))
        }
        LensRuntime::StructuredRecordVector { fields } => {
            let lens = RecordVectorLens::new(&spec.name, fields.clone())?;
            Ok(cpu_runtime(
                lens,
                format!("structured_record_vector:{};cpu_explicit", fields.len()),
            ))
        }
        LensRuntime::StructuredHashedFeature { field, dim, salt } => {
            let lens = HashedFeatureLens::new(&spec.name, field.clone(), *dim, salt.clone())?;
            Ok(cpu_runtime(
                lens,
                format!("structured_hashed_feature:{field}:{dim};cpu_explicit"),
            ))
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
            Ok(cpu_runtime(
                lens,
                format!("structured_reference_graph:{entity_field};cpu_explicit"),
            ))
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
            Ok(cpu_runtime(
                lens,
                format!("structured_set_bag:{};cpu_explicit", vocabulary.len()),
            ))
        }
        LensRuntime::StructuredDerivedFeature { formula } => {
            let lens = DerivedFeatureLens::new(&spec.name, formula.clone())?;
            Ok(cpu_runtime(lens, "structured_derived_feature;cpu_explicit"))
        }
        LensRuntime::StructuredTemporalRecency { config } => {
            let lens = E2RecencyLens::with_name(&spec.name, *config);
            Ok(cpu_runtime(
                lens,
                "structured_temporal_recency;cpu_explicit",
            ))
        }
        LensRuntime::StructuredTemporalPeriodic { config } => {
            let lens = E3PeriodicLens::with_name(&spec.name, *config);
            Ok(cpu_runtime(
                lens,
                "structured_temporal_periodic;cpu_explicit",
            ))
        }
        LensRuntime::StructuredTemporalPositional { config } => {
            let lens = E4PositionalLens::with_name(&spec.name, *config);
            Ok(cpu_runtime(
                lens,
                "structured_temporal_positional;cpu_explicit",
            ))
        }
        LensRuntime::MultimodalAdapter { .. } => {
            let lens = MultimodalAdapterLens::from_lens_spec(spec)?;
            let provider = lens.provider_detail().to_string();
            let placement = if lens.provider().is_gpu() {
                Placement::Gpu
            } else {
                Placement::Cpu
            };
            let proof = if lens.provider().is_gpu() {
                format!("multimodal_onnx_provider_configured:{provider}")
            } else {
                "cpu_runtime_not_gpu_claim".to_string()
            };
            Ok(RuntimeLens {
                lens: Box::new(lens),
                detail: format!("multimodal_adapter;{provider}"),
                provider,
                placement,
                native_batching: true,
                max_batch: spec.max_batch,
                proof,
                gpu_process_required: false,
            })
        }
        LensRuntime::ExternalCmd { .. } => Err(CalyxError::lens_unreachable(
            "external-cmd lenses are not accepted for PH68 scale-audit",
        )),
    }
}

fn cpu_runtime(lens: impl Lens + 'static, detail: impl Into<String>) -> RuntimeLens {
    RuntimeLens {
        lens: Box::new(lens),
        detail: detail.into(),
        provider: "cpu_explicit".to_string(),
        placement: Placement::Cpu,
        native_batching: false,
        max_batch: Some(1),
        proof: "cpu_runtime_not_gpu_claim".to_string(),
        gpu_process_required: false,
    }
}

pub(super) fn association_family(spec: &LensSpec) -> &'static str {
    if is_temporal_sidecar(spec) {
        return "temporal_sidecar";
    }
    match &spec.runtime {
        LensRuntime::Algorithmic { kind }
            if kind.contains("cameo") || kind.contains("actor") || kind.contains("geo") =>
        {
            "entity_cameo_graph"
        }
        LensRuntime::Algorithmic { kind } if kind.contains("token") || kind.contains("multi") => {
            "late_interaction_token"
        }
        LensRuntime::Algorithmic { kind } if kind.contains("sparse") => "lexical_sparse",
        LensRuntime::Algorithmic { kind } if kind.contains("byte") => "byte_char",
        LensRuntime::Algorithmic { .. } => "algorithmic",
        LensRuntime::StructuredTemporalRecency { .. }
        | LensRuntime::StructuredTemporalPeriodic { .. }
        | LensRuntime::StructuredTemporalPositional { .. } => "temporal_sidecar",
        LensRuntime::StructuredReferenceGraph { .. } => "entity_cameo_graph",
        LensRuntime::StructuredCategoricalOneHot { .. }
        | LensRuntime::StructuredOrdinal { .. }
        | LensRuntime::StructuredBoolean { .. }
        | LensRuntime::StructuredScalarField { .. }
        | LensRuntime::StructuredRecordVector { .. }
        | LensRuntime::StructuredHashedFeature { .. }
        | LensRuntime::StructuredSetBag { .. }
        | LensRuntime::StructuredDerivedFeature { .. } => "structured_algorithmic",
        LensRuntime::StaticLookup { .. } => "static_lookup_semantic",
        LensRuntime::CommissionedEntityEmbedding { .. } => "entity_embedding",
        LensRuntime::MultimodalAdapter { .. } => "multimodal_adapter",
        LensRuntime::FastembedSparse { .. } => "lexical_sparse",
        LensRuntime::FastembedBgem3 {
            output: FastembedBgem3Output::Sparse,
            ..
        } => "lexical_sparse",
        LensRuntime::FastembedBgem3 {
            output: FastembedBgem3Output::Colbert,
            ..
        } => "late_interaction_token",
        LensRuntime::FastembedBgem3 {
            output: FastembedBgem3Output::Dense,
            ..
        } => "dense_semantic",
        LensRuntime::FastembedReranker { .. } => "retrieval_reranker",
        LensRuntime::FastembedQwen3 { .. } => "dense_semantic",
        LensRuntime::OnnxColbert { .. } => "late_interaction_token",
        LensRuntime::Onnx { .. }
        | LensRuntime::CandleLocal { .. }
        | LensRuntime::TeiHttp { .. } => "dense_semantic",
        LensRuntime::ExternalCmd { .. } => "external",
    }
}

pub(super) fn is_temporal_sidecar(spec: &LensSpec) -> bool {
    let name = spec.name.to_ascii_lowercase();
    let axis = spec
        .axis
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    name.contains("temporal") || axis.contains("temporal") || axis.contains("as-of")
}

pub(super) fn is_content_modality(modality: Modality) -> bool {
    matches!(
        modality,
        Modality::Text | Modality::Code | Modality::Image | Modality::Audio | Modality::Video
    )
}

fn algorithmic_lens(spec: &LensSpec, kind: &str) -> Result<AlgorithmicLens, CalyxError> {
    match kind {
        "byte" | "byte-features" => Ok(AlgorithmicLens::byte_features(&spec.name, spec.modality)),
        "scalar" => Ok(AlgorithmicLens::scalar(&spec.name, spec.modality)),
        "ast-style" => Ok(AlgorithmicLens::ast_style(&spec.name, spec.modality)),
        "gdelt-cameo" | "gdelt_cameo" => {
            Ok(AlgorithmicLens::gdelt_cameo(&spec.name, spec.modality))
        }
        "gdelt-actor-geo" | "gdelt_actor_geo" => Ok(AlgorithmicLens::gdelt_actor_geo(
            &spec.name,
            spec.modality,
            dim(spec.output),
        )),
        "sparse" | "sparse-keywords" => Ok(AlgorithmicLens::sparse_keywords(
            &spec.name,
            spec.modality,
            dim(spec.output),
        )),
        "token-hash" | "token_hash" | "multi-hash" | "multi_hash" => Ok(
            AlgorithmicLens::token_hash(&spec.name, spec.modality, dim(spec.output)),
        ),
        other => Err(CalyxError::lens_unreachable(format!(
            "scale-audit does not support algorithmic kind {other}"
        ))),
    }
}
