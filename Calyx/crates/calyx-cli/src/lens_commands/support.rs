use std::fs;
use std::path::Path;
use std::sync::Arc;

use calyx_core::{CalyxError, Input, Lens, LensId, Modality, Result, SlotShape, SlotVector};
use calyx_registry::{
    AlgorithmicLens, CandleLens, FastembedBgem3Lens, FastembedQwen3Lens, FastembedRerankerLens,
    FastembedSparseLens, FrozenLensContract, LensDType, LensRuntime, LensSpec,
    MultimodalAdapterLens, NormPolicy, OnnxColbertLens, OnnxLens, Registry, StaticLookupLens,
    TeiHttpLens, frozen::sha256_digest,
};
use serde_json::Value;

use crate::error::{CliError, CliResult};

const DEFAULT_COLBERT_ONNX: &str = "onnx/model_int8.onnx";

pub(crate) struct PreparedRuntimeLens {
    pub(crate) lens: Arc<dyn Lens>,
    pub(crate) contract: FrozenLensContract,
    pub(crate) spec: LensSpec,
}

pub(crate) fn runtime_name(runtime: &LensRuntime) -> &'static str {
    match runtime {
        LensRuntime::Algorithmic { .. } => "algorithmic",
        LensRuntime::TeiHttp { .. } => "tei_http",
        LensRuntime::CandleLocal { .. } => "candle_local",
        LensRuntime::Onnx { .. } => "onnx",
        LensRuntime::OnnxColbert { .. } => "onnx_colbert",
        LensRuntime::FastembedSparse { .. } => "fastembed_sparse",
        LensRuntime::FastembedBgem3 { .. } => "fastembed_bgem3",
        LensRuntime::FastembedReranker { .. } => "fastembed_reranker",
        LensRuntime::FastembedQwen3 { .. } => "fastembed_qwen3",
        LensRuntime::StaticLookup { .. } => "static_lookup",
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

pub(crate) fn register_manifest_snapshot(
    registry: &mut Registry,
    spec: LensSpec,
) -> Result<LensId> {
    let contract = frozen_contract_from_spec(&spec)?;
    let lens = ManifestSnapshotLens {
        id: contract.lens_id(),
        shape: spec.output,
        modality: spec.modality,
    };
    registry.register_frozen_arc_with_spec(Arc::new(lens), contract, spec)
}

pub(crate) fn prepare_manifest_runtime(spec: LensSpec) -> Result<PreparedRuntimeLens> {
    match &spec.runtime {
        LensRuntime::Onnx { .. } => {
            let lens = OnnxLens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::OnnxColbert { .. } => {
            let lens = OnnxColbertLens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::FastembedSparse { .. } => {
            let lens = FastembedSparseLens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::FastembedBgem3 { .. } => {
            let lens = FastembedBgem3Lens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::FastembedReranker { .. } => {
            let lens = FastembedRerankerLens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::FastembedQwen3 { .. } => {
            let lens = FastembedQwen3Lens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::CandleLocal { .. } => {
            let lens = CandleLens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::StaticLookup { .. } => {
            let lens = StaticLookupLens::from_lens_spec(&spec)?;
            let contract = lens.contract().clone();
            Ok(prepared(lens, contract, spec))
        }
        LensRuntime::MultimodalAdapter { .. } => {
            let lens = MultimodalAdapterLens::from_lens_spec(&spec)?;
            let contract = lens.contract();
            Ok(prepared(lens, contract, spec))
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
        LensRuntime::ExternalCmd { .. } => Err(CalyxError::lens_unreachable(
            "manifest runtime registration does not load external-cmd lenses",
        )),
    }
}

fn frozen_contract_from_spec(spec: &LensSpec) -> Result<FrozenLensContract> {
    let (corpus_hash, modality, norm_policy) = match &spec.runtime {
        LensRuntime::Onnx { model_id, files } => {
            let config = files.get(2).ok_or_else(|| {
                config_invalid("LensRuntime::Onnx requires model, tokenizer, and config paths")
            })?;
            let pooling = onnx_pooling_from_config(config)?;
            let norm = format!("{:?}", spec.norm_policy);
            (
                sha256_digest(&[
                    b"onnx-custom-v1",
                    model_id.as_bytes(),
                    pooling.as_bytes(),
                    norm.as_bytes(),
                ]),
                spec.modality,
                spec.norm_policy,
            )
        }
        LensRuntime::OnnxColbert { model_id, .. } => (
            sha256_digest(&[
                b"onnx-colbert-token-v1",
                model_id.as_bytes(),
                DEFAULT_COLBERT_ONNX.as_bytes(),
                b"attention-mask-unpooled-finite",
            ]),
            Modality::Text,
            NormPolicy::Finite,
        ),
        LensRuntime::FastembedSparse { model_id, .. } => {
            let model_code = fastembed_sparse_model_code(model_id)?;
            (
                sha256_digest(&[b"fastembed-sparse-v1", model_code.as_bytes()]),
                Modality::Text,
                NormPolicy::Finite,
            )
        }
        _ => (spec.corpus_hash, spec.modality, spec.norm_policy),
    };
    Ok(FrozenLensContract::new(
        spec.name.clone(),
        spec.weights_sha256,
        corpus_hash,
        spec.output,
        modality,
        LensDType::F32,
        norm_policy,
    ))
}

fn fastembed_sparse_model_code(model_id: &str) -> Result<&'static str> {
    match model_id.trim().to_ascii_lowercase().as_str() {
        "qdrant/splade_pp_en_v1" | "prithivida/splade_pp_en_v1" | "splade_pp_en_v1" => {
            Ok("Qdrant/Splade_PP_en_v1")
        }
        "baai/bge-m3" | "bge-m3" => Ok("BAAI/bge-m3"),
        other => Err(CalyxError::lens_unreachable(format!(
            "unsupported fastembed sparse model {other}"
        ))),
    }
}

fn onnx_pooling_from_config(path: &Path) -> Result<&'static str> {
    let bytes = fs::read(path).map_err(|err| {
        config_invalid(format!("read ONNX config {} failed: {err}", path.display()))
    })?;
    let value: Value = serde_json::from_slice(&bytes).map_err(|err| {
        config_invalid(format!(
            "parse ONNX config {} failed: {err}",
            path.display()
        ))
    })?;
    let Some(raw) = value
        .get("pooling")
        .or_else(|| value.get("pooling_policy"))
        .and_then(Value::as_str)
    else {
        return Ok("mean");
    };
    match raw {
        "mean" => Ok("mean"),
        "cls" => Ok("cls"),
        "last_token" | "last-token" => Ok("last_token"),
        other => Err(config_invalid(format!("unsupported ONNX pooling {other}"))),
    }
}

fn config_invalid(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: "CALYX_LENS_CONFIG_INVALID",
        message: message.into(),
        remediation: "fix the lensforge manifest or regenerated artifacts",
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

struct ManifestSnapshotLens {
    id: LensId,
    shape: SlotShape,
    modality: Modality,
}

impl Lens for ManifestSnapshotLens {
    fn id(&self) -> LensId {
        self.id
    }

    fn shape(&self) -> SlotShape {
        self.shape
    }

    fn modality(&self) -> Modality {
        self.modality
    }

    fn measure(&self, _input: &Input) -> Result<SlotVector> {
        Err(CalyxError::lens_unreachable(
            "manifest snapshot registry entry has no loaded runtime",
        ))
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
