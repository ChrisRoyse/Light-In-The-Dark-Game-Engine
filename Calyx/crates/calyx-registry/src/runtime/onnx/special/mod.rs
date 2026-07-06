use std::path::PathBuf;
use std::sync::Mutex;

use calyx_core::{CalyxError, Input, Lens, LensId, Modality, Result, SlotShape, SlotVector};
use fastembed::{
    Bgem3Embedding, Bgem3InitOptions, Bgem3Model, RerankInitOptions, RerankerModel,
    SparseInitOptions, SparseModel, SparseTextEmbedding, TextRerank,
};

use super::cuda_guard::CudaDropGuard;
use super::{OnnxModelFiles, OnnxProviderPolicy};
use crate::frozen::{FrozenLensContract, NormPolicy};
use crate::spec::{FastembedBgem3Output, LensRuntime, LensSpec, default_recall_delta};

mod models;
mod vectors;

use models::{
    BGE_M3_DENSE_DIM, BGE_M3_SPARSE_DIM, bgem3_corpus_token, bgem3_model_from_name, bgem3_norm,
    bgem3_runtime_name, bgem3_shape, reranker_model_from_name, sparse_dim, sparse_model_from_name,
};
use vectors::{
    contract, dense_batch, ensure_spec_match, input_texts, leak_cuda_model, lock_model,
    multi_batch, rerank_pair, single_vector, sparse_batch, sparse_shape_dim, special_files,
};

pub struct FastembedSparseLens {
    id: LensId,
    contract: FrozenLensContract,
    files: OnnxModelFiles,
    provider_policy: OnnxProviderPolicy,
    model: Option<Mutex<SparseTextEmbedding>>,
}

pub struct FastembedBgem3Lens {
    id: LensId,
    output: FastembedBgem3Output,
    contract: FrozenLensContract,
    files: OnnxModelFiles,
    provider_policy: OnnxProviderPolicy,
    model: Option<Mutex<Bgem3Embedding>>,
}

pub struct FastembedRerankerLens {
    id: LensId,
    contract: FrozenLensContract,
    files: OnnxModelFiles,
    provider_policy: OnnxProviderPolicy,
    model: Option<Mutex<TextRerank>>,
}

impl FastembedSparseLens {
    pub fn from_model_name_with_policy(
        name: impl Into<String>,
        model_name: &str,
        cache_dir: PathBuf,
        provider_policy: OnnxProviderPolicy,
    ) -> Result<Self> {
        let model_name = sparse_model_from_name(model_name)?;
        Self::from_model_with_policy(name, model_name, cache_dir, provider_policy)
    }

    pub fn from_model_with_policy(
        name: impl Into<String>,
        model_name: SparseModel,
        cache_dir: PathBuf,
        provider_policy: OnnxProviderPolicy,
    ) -> Result<Self> {
        super::dynamic_ort::ensure_dynamic_ort(provider_policy)?;
        let name = name.into();
        let info = SparseTextEmbedding::get_model_info(&model_name);
        let model = SparseTextEmbedding::try_new(
            SparseInitOptions::new(model_name.clone())
                .with_cache_dir(cache_dir.clone())
                .with_show_download_progress(false)
                .with_intra_threads(1)
                .with_execution_providers(super::fastembed_runtime::execution_providers(
                    provider_policy,
                )),
        )
        .map_err(|err| CalyxError::lens_unreachable(format!("sparse init failed: {err}")))?;
        let model = CudaDropGuard::new(model, provider_policy);
        let files = special_files(
            &cache_dir,
            &info.model_code,
            &info.model_file,
            &info.additional_files,
        )?;
        let shape = SlotShape::Sparse(sparse_dim(&model_name));
        let contract = contract(
            name,
            &files,
            shape,
            NormPolicy::Finite,
            &[b"fastembed-sparse-v1", info.model_code.as_bytes()],
        )?;
        Ok(Self::new(
            contract,
            files,
            provider_policy,
            model.into_inner(),
        ))
    }

    pub fn from_lens_spec(spec: &LensSpec) -> Result<Self> {
        let LensRuntime::FastembedSparse { model_id, .. } = &spec.runtime else {
            return Err(super::config_invalid(
                "LensSpec runtime is not fastembed-sparse",
            ));
        };
        let lens = Self::from_model_name_with_policy(
            spec.name.clone(),
            model_id,
            super::fastembed_runtime::default_cache_root(),
            OnnxProviderPolicy::CudaFailLoud,
        )?;
        ensure_spec_match(lens.shape(), lens.contract.weights_sha256(), spec)?;
        Ok(lens)
    }

    fn new(
        contract: FrozenLensContract,
        files: OnnxModelFiles,
        provider_policy: OnnxProviderPolicy,
        model: SparseTextEmbedding,
    ) -> Self {
        Self {
            id: contract.lens_id(),
            contract,
            files,
            provider_policy,
            model: Some(Mutex::new(model)),
        }
    }

    pub fn contract(&self) -> &FrozenLensContract {
        &self.contract
    }

    pub fn files(&self) -> &OnnxModelFiles {
        &self.files
    }

    pub fn provider_policy(&self) -> &'static str {
        self.provider_policy.as_str()
    }

    pub fn lens_spec(&self) -> LensSpec {
        LensSpec {
            name: self.contract.name().to_string(),
            runtime: LensRuntime::FastembedSparse {
                model_id: self.files.model_code.clone(),
                files: self.files.artifact_paths(),
            },
            output: self.contract.shape(),
            modality: self.contract.modality(),
            weights_sha256: self.contract.weights_sha256(),
            corpus_hash: self.contract.corpus_hash(),
            norm_policy: self.contract.norm_policy(),
            max_batch: None,
            axis: None,
            asymmetry: calyx_core::Asymmetry::None,
            quant_default: calyx_core::QuantPolicy::turboquant_default(),
            truncate_dim: None,
            recall_delta: default_recall_delta(),
            retrieval_only: false,
            excluded_from_dedup: false,
        }
    }
}

impl FastembedBgem3Lens {
    pub fn from_model_name_with_policy(
        name: impl Into<String>,
        model_name: &str,
        output: FastembedBgem3Output,
        cache_dir: PathBuf,
        provider_policy: OnnxProviderPolicy,
    ) -> Result<Self> {
        let model_name = bgem3_model_from_name(model_name)?;
        Self::from_model_with_policy(name, model_name, output, cache_dir, provider_policy)
    }

    pub fn from_model_with_policy(
        name: impl Into<String>,
        model_name: Bgem3Model,
        output: FastembedBgem3Output,
        cache_dir: PathBuf,
        provider_policy: OnnxProviderPolicy,
    ) -> Result<Self> {
        super::dynamic_ort::ensure_dynamic_ort(provider_policy)?;
        let name = name.into();
        let info = Bgem3Embedding::get_model_info(&model_name);
        let model = Bgem3Embedding::try_new(
            Bgem3InitOptions::new(model_name)
                .with_cache_dir(cache_dir.clone())
                .with_show_download_progress(false)
                .with_intra_threads(1)
                .with_execution_providers(super::fastembed_runtime::execution_providers(
                    provider_policy,
                )),
        )
        .map_err(|err| CalyxError::lens_unreachable(format!("BGE-M3 init failed: {err}")))?;
        let model = CudaDropGuard::new(model, provider_policy);
        let files = special_files(
            &cache_dir,
            &info.model_code,
            &info.model_file,
            &info.additional_files,
        )?;
        let contract = contract(
            name,
            &files,
            bgem3_shape(output),
            bgem3_norm(output),
            &[
                b"fastembed-bgem3-v1",
                info.model_code.as_bytes(),
                bgem3_corpus_token(output),
            ],
        )?;
        Ok(Self::new(
            contract,
            files,
            provider_policy,
            output,
            model.into_inner(),
        ))
    }

    pub fn from_lens_spec(spec: &LensSpec) -> Result<Self> {
        let LensRuntime::FastembedBgem3 {
            model_id, output, ..
        } = &spec.runtime
        else {
            return Err(super::config_invalid(
                "LensSpec runtime is not fastembed-bgem3",
            ));
        };
        let lens = Self::from_model_name_with_policy(
            spec.name.clone(),
            model_id,
            *output,
            super::fastembed_runtime::default_cache_root(),
            OnnxProviderPolicy::CudaFailLoud,
        )?;
        ensure_spec_match(lens.shape(), lens.contract.weights_sha256(), spec)?;
        Ok(lens)
    }

    fn new(
        contract: FrozenLensContract,
        files: OnnxModelFiles,
        provider_policy: OnnxProviderPolicy,
        output: FastembedBgem3Output,
        model: Bgem3Embedding,
    ) -> Self {
        Self {
            id: contract.lens_id(),
            output,
            contract,
            files,
            provider_policy,
            model: Some(Mutex::new(model)),
        }
    }

    pub fn contract(&self) -> &FrozenLensContract {
        &self.contract
    }

    pub fn files(&self) -> &OnnxModelFiles {
        &self.files
    }

    pub fn provider_policy(&self) -> &'static str {
        self.provider_policy.as_str()
    }

    pub fn runtime_name(&self) -> &'static str {
        bgem3_runtime_name(self.output)
    }

    pub fn lens_spec(&self) -> LensSpec {
        LensSpec {
            name: self.contract.name().to_string(),
            runtime: LensRuntime::FastembedBgem3 {
                model_id: self.files.model_code.clone(),
                files: self.files.artifact_paths(),
                output: self.output,
            },
            output: self.contract.shape(),
            modality: self.contract.modality(),
            weights_sha256: self.contract.weights_sha256(),
            corpus_hash: self.contract.corpus_hash(),
            norm_policy: self.contract.norm_policy(),
            max_batch: None,
            axis: None,
            asymmetry: calyx_core::Asymmetry::None,
            quant_default: calyx_core::QuantPolicy::turboquant_default(),
            truncate_dim: None,
            recall_delta: default_recall_delta(),
            retrieval_only: false,
            excluded_from_dedup: false,
        }
    }
}

impl FastembedRerankerLens {
    pub fn from_model_name_with_policy(
        name: impl Into<String>,
        model_name: &str,
        cache_dir: PathBuf,
        provider_policy: OnnxProviderPolicy,
    ) -> Result<Self> {
        let model_name = reranker_model_from_name(model_name)?;
        Self::from_model_with_policy(name, model_name, cache_dir, provider_policy)
    }

    pub fn from_model_with_policy(
        name: impl Into<String>,
        model_name: RerankerModel,
        cache_dir: PathBuf,
        provider_policy: OnnxProviderPolicy,
    ) -> Result<Self> {
        super::dynamic_ort::ensure_dynamic_ort(provider_policy)?;
        let name = name.into();
        let info = TextRerank::get_model_info(&model_name);
        let model = TextRerank::try_new(
            RerankInitOptions::new(model_name)
                .with_cache_dir(cache_dir.clone())
                .with_show_download_progress(false)
                .with_intra_threads(1)
                .with_execution_providers(super::fastembed_runtime::execution_providers(
                    provider_policy,
                )),
        )
        .map_err(|err| CalyxError::lens_unreachable(format!("reranker init failed: {err}")))?;
        let model = CudaDropGuard::new(model, provider_policy);
        let files = special_files(
            &cache_dir,
            &info.model_code,
            &info.model_file,
            &info.additional_files,
        )?;
        let contract = contract(
            name,
            &files,
            SlotShape::Dense(1),
            NormPolicy::Finite,
            &[b"fastembed-reranker-v1", info.model_code.as_bytes()],
        )?;
        Ok(Self::new(
            contract,
            files,
            provider_policy,
            model.into_inner(),
        ))
    }

    pub fn from_lens_spec(spec: &LensSpec) -> Result<Self> {
        let LensRuntime::FastembedReranker { model_id, .. } = &spec.runtime else {
            return Err(super::config_invalid(
                "LensSpec runtime is not fastembed-reranker",
            ));
        };
        let lens = Self::from_model_name_with_policy(
            spec.name.clone(),
            model_id,
            super::fastembed_runtime::default_cache_root(),
            OnnxProviderPolicy::CudaFailLoud,
        )?;
        ensure_spec_match(lens.shape(), lens.contract.weights_sha256(), spec)?;
        Ok(lens)
    }

    fn new(
        contract: FrozenLensContract,
        files: OnnxModelFiles,
        provider_policy: OnnxProviderPolicy,
        model: TextRerank,
    ) -> Self {
        Self {
            id: contract.lens_id(),
            contract,
            files,
            provider_policy,
            model: Some(Mutex::new(model)),
        }
    }

    pub fn contract(&self) -> &FrozenLensContract {
        &self.contract
    }

    pub fn files(&self) -> &OnnxModelFiles {
        &self.files
    }

    pub fn provider_policy(&self) -> &'static str {
        self.provider_policy.as_str()
    }

    pub fn lens_spec(&self) -> LensSpec {
        LensSpec {
            name: self.contract.name().to_string(),
            runtime: LensRuntime::FastembedReranker {
                model_id: self.files.model_code.clone(),
                files: self.files.artifact_paths(),
            },
            output: self.contract.shape(),
            modality: self.contract.modality(),
            weights_sha256: self.contract.weights_sha256(),
            corpus_hash: self.contract.corpus_hash(),
            norm_policy: self.contract.norm_policy(),
            max_batch: None,
            axis: None,
            asymmetry: calyx_core::Asymmetry::None,
            quant_default: calyx_core::QuantPolicy::turboquant_default(),
            truncate_dim: None,
            recall_delta: default_recall_delta(),
            retrieval_only: false,
            excluded_from_dedup: false,
        }
    }
}

impl Lens for FastembedSparseLens {
    fn id(&self) -> LensId {
        self.id
    }

    fn shape(&self) -> SlotShape {
        self.contract.shape()
    }

    fn modality(&self) -> Modality {
        Modality::Text
    }

    fn measure(&self, input: &Input) -> Result<SlotVector> {
        single_vector(self.id, self.measure_batch(std::slice::from_ref(input))?)
    }

    fn measure_batch(&self, inputs: &[Input]) -> Result<Vec<SlotVector>> {
        if inputs.is_empty() {
            return Ok(Vec::new());
        }
        let texts = input_texts(self, inputs)?;
        let mut model = lock_model(&self.model, "sparse")?;
        let embeddings = model.embed(texts, None).map_err(|err| {
            CalyxError::lens_unreachable(format!("sparse inference failed: {err}"))
        })?;
        sparse_batch(embeddings, sparse_shape_dim(self.shape()), inputs.len())
    }
}

impl Lens for FastembedBgem3Lens {
    fn id(&self) -> LensId {
        self.id
    }

    fn shape(&self) -> SlotShape {
        self.contract.shape()
    }

    fn modality(&self) -> Modality {
        Modality::Text
    }

    fn measure(&self, input: &Input) -> Result<SlotVector> {
        single_vector(self.id, self.measure_batch(std::slice::from_ref(input))?)
    }

    fn measure_batch(&self, inputs: &[Input]) -> Result<Vec<SlotVector>> {
        if inputs.is_empty() {
            return Ok(Vec::new());
        }
        let texts = input_texts(self, inputs)?;
        let mut model = lock_model(&self.model, "BGE-M3")?;
        let output = model.embed(texts, None).map_err(|err| {
            CalyxError::lens_unreachable(format!("BGE-M3 inference failed: {err}"))
        })?;
        match self.output {
            FastembedBgem3Output::Dense => {
                dense_batch(output.dense, BGE_M3_DENSE_DIM, inputs.len())
            }
            FastembedBgem3Output::Sparse => {
                sparse_batch(output.sparse, BGE_M3_SPARSE_DIM, inputs.len())
            }
            FastembedBgem3Output::Colbert => {
                multi_batch(output.colbert, BGE_M3_DENSE_DIM, inputs.len())
            }
        }
    }
}

impl Lens for FastembedRerankerLens {
    fn id(&self) -> LensId {
        self.id
    }

    fn shape(&self) -> SlotShape {
        SlotShape::Dense(1)
    }

    fn modality(&self) -> Modality {
        Modality::Text
    }

    fn measure(&self, input: &Input) -> Result<SlotVector> {
        single_vector(self.id, self.measure_batch(std::slice::from_ref(input))?)
    }

    fn measure_batch(&self, inputs: &[Input]) -> Result<Vec<SlotVector>> {
        let mut out = Vec::with_capacity(inputs.len());
        for input in inputs {
            let text = crate::runtime::common::text_from_input(self, input)?;
            let (query, doc) = rerank_pair(text);
            let mut model = lock_model(&self.model, "reranker")?;
            let results = model
                .rerank(query, [doc], false, Some(1))
                .map_err(|err| CalyxError::lens_unreachable(format!("rerank failed: {err}")))?;
            let score = results
                .first()
                .ok_or_else(|| CalyxError::lens_dim_mismatch("reranker returned no score"))?
                .score;
            vectors::ensure_finite("reranker score", &[score])?;
            out.push(SlotVector::Dense {
                dim: 1,
                data: vec![score],
            });
        }
        Ok(out)
    }
}

impl Drop for FastembedSparseLens {
    fn drop(&mut self) {
        leak_cuda_model(&mut self.model, self.provider_policy);
    }
}

impl Drop for FastembedBgem3Lens {
    fn drop(&mut self) {
        leak_cuda_model(&mut self.model, self.provider_policy);
    }
}

impl Drop for FastembedRerankerLens {
    fn drop(&mut self) {
        leak_cuda_model(&mut self.model, self.provider_policy);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::frozen::LensDType;

    use super::*;

    fn files(model_code: &str) -> OnnxModelFiles {
        OnnxModelFiles {
            cache_dir: PathBuf::from("cache"),
            model_code: model_code.to_string(),
            model_file: PathBuf::from("model.onnx"),
            tokenizer: PathBuf::from("tokenizer.json"),
            config: PathBuf::from("config.json"),
            special_tokens_map: PathBuf::from("special_tokens_map.json"),
            tokenizer_config: PathBuf::from("tokenizer_config.json"),
            contract_paths: vec![PathBuf::from("contract-model.onnx")],
        }
    }

    fn contract(name: &str, shape: SlotShape, norm_policy: NormPolicy) -> FrozenLensContract {
        FrozenLensContract::new(
            name.to_string(),
            [0x11; 32],
            [0x22; 32],
            shape,
            Modality::Text,
            LensDType::F32,
            norm_policy,
        )
    }

    #[test]
    fn fastembed_special_lens_specs_declare_runtime_contracts() {
        let sparse_contract = contract("sparse", SlotShape::Sparse(30_522), NormPolicy::Finite);
        let sparse = FastembedSparseLens {
            id: sparse_contract.lens_id(),
            contract: sparse_contract.clone(),
            files: files("qdrant/splade_pp_en_v1"),
            provider_policy: OnnxProviderPolicy::CpuExplicit,
            model: None,
        };
        let sparse_spec = sparse.lens_spec();
        assert_eq!(sparse_spec.declared_contract(), sparse_contract);
        assert!(matches!(
            sparse_spec.runtime,
            LensRuntime::FastembedSparse { ref model_id, ref files }
                if model_id == "qdrant/splade_pp_en_v1"
                    && files == &vec![PathBuf::from("contract-model.onnx")]
        ));

        let bgem3_contract = contract("bgem3", SlotShape::Dense(1024), NormPolicy::unit());
        let bgem3 = FastembedBgem3Lens {
            id: bgem3_contract.lens_id(),
            output: FastembedBgem3Output::Dense,
            contract: bgem3_contract.clone(),
            files: files("BAAI/bge-m3"),
            provider_policy: OnnxProviderPolicy::CpuExplicit,
            model: None,
        };
        let bgem3_spec = bgem3.lens_spec();
        assert_eq!(bgem3_spec.declared_contract(), bgem3_contract);
        assert!(matches!(
            bgem3_spec.runtime,
            LensRuntime::FastembedBgem3 {
                ref model_id,
                ref files,
                output
            } if model_id == "BAAI/bge-m3"
                && files == &vec![PathBuf::from("contract-model.onnx")]
                && output == FastembedBgem3Output::Dense
        ));

        let reranker_contract = contract("reranker", SlotShape::Dense(1), NormPolicy::Finite);
        let reranker = FastembedRerankerLens {
            id: reranker_contract.lens_id(),
            contract: reranker_contract.clone(),
            files: files("BAAI/bge-reranker-v2-m3"),
            provider_policy: OnnxProviderPolicy::CpuExplicit,
            model: None,
        };
        let reranker_spec = reranker.lens_spec();
        assert_eq!(reranker_spec.declared_contract(), reranker_contract);
        assert!(matches!(
            reranker_spec.runtime,
            LensRuntime::FastembedReranker { ref model_id, ref files }
                if model_id == "BAAI/bge-reranker-v2-m3"
                    && files == &vec![PathBuf::from("contract-model.onnx")]
        ));
    }
}
