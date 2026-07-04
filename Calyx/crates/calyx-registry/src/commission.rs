use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Input, Lens, LensId, Modality, Result, SlotShape,
    SlotVector,
};
use serde::{Deserialize, Serialize};

use crate::frozen::{FrozenLensContract, LensDType, NormPolicy, sha256_digest};
use crate::runtime::common::{hash_files, normalize_unit};
use crate::spec::{LensRuntime, LensSpec};
use crate::{Registry, ensure_input_modality};

mod algorithmic_manifest;
mod manifest;
mod manifest_metadata;
mod manifest_runtime;
#[cfg(test)]
mod tests;

pub use manifest::{
    LensForgeFile, LensForgeManifest, LensForgeShape, lens_spec_from_manifest,
    lens_spec_from_manifest_path, lens_spec_from_manifest_with_license_override,
};
pub use manifest_metadata::{
    lens_spec_metadata_from_manifest, lens_spec_metadata_from_manifest_path,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommissionRequest {
    pub name: String,
    pub base_model: String,
    pub corpus: Vec<Vec<u8>>,
    pub output_dim: u32,
    pub modality: Modality,
    pub axis: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CommissionedLensArtifact {
    pub lens_id: LensId,
    pub artifact_path: PathBuf,
    pub weights_sha256: [u8; 32],
    pub corpus_hash: [u8; 32],
    pub contract: FrozenLensContract,
    pub spec: LensSpec,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommissionedEntityRecord {
    pub entity_id: String,
    pub corpus: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommissionedEntityEmbeddingRequest {
    pub name: String,
    pub base_model: String,
    pub records: Vec<CommissionedEntityRecord>,
    pub output_dim: u32,
    pub axis: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CommissionedEntityEmbeddingArtifact {
    pub lens_id: LensId,
    pub embeddings_file: PathBuf,
    pub entity_vocab_file: PathBuf,
    pub commission_artifact: CommissionedLensArtifact,
    pub weights_sha256: [u8; 32],
    pub corpus_hash: [u8; 32],
    pub contract: FrozenLensContract,
    pub spec: LensSpec,
    pub row_count: u32,
    pub token_vocabulary: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct CommissionedLens {
    artifact: CommissionedLensArtifact,
}

#[derive(Clone, Debug)]
pub struct CommissionedEntityEmbeddingLens {
    id: LensId,
    contract: FrozenLensContract,
    spec: LensSpec,
    vocab: EntityEmbeddingVocabFile,
    matrix: EntityEmbeddingMatrix,
}

const ENTITY_EMBEDDING_MAGIC: &[u8; 8] = b"CXENTEMB";
const ENTITY_EMBEDDING_HEADER_LEN: usize = 24;
const ENTITY_EMBEDDING_DTYPE_F32: u8 = 3;
const ENTITY_EMBEDDING_FORMAT: &str = "calyx-commissioned-entity-embedding-v1";

pub fn commission_lens(
    request: &CommissionRequest,
    artifact_dir: &Path,
) -> Result<CommissionedLensArtifact> {
    std::fs::create_dir_all(artifact_dir).map_err(|err| {
        calyx_core::CalyxError::lens_unreachable(format!(
            "create artifact dir {} failed: {err}",
            artifact_dir.display()
        ))
    })?;
    let corpus_parts = request.corpus.iter().map(Vec::as_slice).collect::<Vec<_>>();
    let axis = request.axis.clone().unwrap_or_else(|| request.name.clone());
    let corpus_hash = sha256_digest(&corpus_parts);
    let weights_sha256 = sha256_digest(&[
        b"commissioned-lens-v1",
        request.base_model.as_bytes(),
        &corpus_hash,
    ]);
    let contract = FrozenLensContract::new(
        request.name.clone(),
        weights_sha256,
        corpus_hash,
        SlotShape::Dense(request.output_dim),
        request.modality,
        LensDType::F32,
        NormPolicy::None,
    );
    let lens_id = contract.lens_id();
    let artifact_path = artifact_dir.join(format!("{lens_id}.commissioned.json"));
    let artifact_bytes = serde_json::to_vec(&(
        &request.name,
        &request.base_model,
        request.output_dim,
        &weights_sha256,
        &corpus_hash,
    ))
    .map_err(|err| {
        calyx_core::CalyxError::lens_unreachable(format!("encode artifact failed: {err}"))
    })?;
    std::fs::write(&artifact_path, artifact_bytes).map_err(|err| {
        calyx_core::CalyxError::lens_unreachable(format!(
            "write artifact {} failed: {err}",
            artifact_path.display()
        ))
    })?;
    let spec = LensSpec {
        name: request.name.clone(),
        runtime: LensRuntime::Algorithmic {
            kind: format!("commissioned:{}", request.base_model),
        },
        output: SlotShape::Dense(request.output_dim),
        modality: request.modality,
        weights_sha256,
        corpus_hash,
        norm_policy: NormPolicy::None,
        max_batch: None,
        axis: Some(axis),
        asymmetry: calyx_core::Asymmetry::None,
        quant_default: calyx_core::QuantPolicy::turboquant_default(),
        truncate_dim: None,
        recall_delta: crate::spec::default_recall_delta(),
        retrieval_only: false,
        excluded_from_dedup: false,
    };
    Ok(CommissionedLensArtifact {
        lens_id,
        artifact_path,
        weights_sha256,
        corpus_hash,
        contract,
        spec,
    })
}

pub fn commission_entity_embedding_lens(
    request: &CommissionedEntityEmbeddingRequest,
    artifact_dir: &Path,
) -> Result<CommissionedEntityEmbeddingArtifact> {
    validate_non_empty_name("commissioned entity embedding name", &request.name)?;
    validate_non_empty_name(
        "commissioned entity embedding base_model",
        &request.base_model,
    )?;
    if request.output_dim == 0 {
        return Err(config_invalid(
            "commissioned entity embedding output_dim must be greater than zero",
        ));
    }
    fs::create_dir_all(artifact_dir).map_err(|err| {
        CalyxError::lens_unreachable(format!(
            "create commissioned entity artifact dir {} failed: {err}",
            artifact_dir.display()
        ))
    })?;

    let records = canonical_entity_records(&request.records)?;
    let token_vocabulary = token_vocabulary(&records, request.output_dim)?;
    let token_index = token_vocabulary
        .iter()
        .enumerate()
        .map(|(index, token)| (token.as_str(), index))
        .collect::<BTreeMap<_, _>>();
    let document_frequency = document_frequency(&records);
    let vectors = records
        .iter()
        .map(|record| {
            entity_vector(
                record,
                request.output_dim,
                &token_index,
                &document_frequency,
                records.len(),
            )
        })
        .collect::<Result<Vec<_>>>()?;

    let commission_corpus = records
        .iter()
        .map(|record| {
            let mut bytes = Vec::with_capacity(record.entity_id.len() + 1 + record.corpus.len());
            bytes.extend_from_slice(record.entity_id.as_bytes());
            bytes.push(0);
            bytes.extend_from_slice(&record.corpus);
            bytes
        })
        .collect::<Vec<_>>();
    let commission_request = CommissionRequest {
        name: format!("{}::entity_embedding_provenance", request.name),
        base_model: request.base_model.clone(),
        corpus: commission_corpus,
        output_dim: request.output_dim,
        modality: Modality::Text,
        axis: request.axis.clone(),
    };
    let commission_artifact =
        commission_lens(&commission_request, &artifact_dir.join("commission"))?;

    let embeddings_file = artifact_dir.join(format!("{}.entity-embeddings.cxemb", request.name));
    let entity_vocab_file = artifact_dir.join(format!("{}.entity-vocab.json", request.name));
    write_entity_matrix(&embeddings_file, request.output_dim, &vectors)?;

    let vocab = EntityEmbeddingVocabFile {
        format: ENTITY_EMBEDDING_FORMAT.to_string(),
        name: request.name.clone(),
        base_model: request.base_model.clone(),
        entity_ids: records
            .iter()
            .map(|record| record.entity_id.clone())
            .collect(),
        token_vocabulary: token_vocabulary.clone(),
        corpus_hash: hex32(&commission_artifact.corpus_hash),
        output_dim: request.output_dim,
    };
    fs::write(
        &entity_vocab_file,
        serde_json::to_vec_pretty(&vocab)
            .map_err(|err| config_invalid(format!("encode entity vocab failed: {err}")))?,
    )
    .map_err(|err| {
        CalyxError::lens_unreachable(format!(
            "write entity vocab {} failed: {err}",
            entity_vocab_file.display()
        ))
    })?;

    let weights_sha256 = hash_files(&[embeddings_file.clone(), entity_vocab_file.clone()])?;
    let contract = FrozenLensContract::new(
        request.name.clone(),
        weights_sha256,
        commission_artifact.corpus_hash,
        SlotShape::Dense(request.output_dim),
        Modality::Text,
        LensDType::F32,
        NormPolicy::unit(),
    );
    let lens_id = contract.lens_id();
    let spec = LensSpec {
        name: request.name.clone(),
        runtime: LensRuntime::CommissionedEntityEmbedding {
            embeddings_file: embeddings_file.clone(),
            entity_vocab: entity_vocab_file.clone(),
            dim: request.output_dim,
        },
        output: SlotShape::Dense(request.output_dim),
        modality: Modality::Text,
        weights_sha256,
        corpus_hash: commission_artifact.corpus_hash,
        norm_policy: NormPolicy::unit(),
        max_batch: None,
        axis: request.axis.clone(),
        asymmetry: calyx_core::Asymmetry::None,
        quant_default: calyx_core::QuantPolicy::turboquant_default(),
        truncate_dim: None,
        recall_delta: crate::spec::default_recall_delta(),
        retrieval_only: false,
        excluded_from_dedup: false,
    };

    Ok(CommissionedEntityEmbeddingArtifact {
        lens_id,
        embeddings_file,
        entity_vocab_file,
        commission_artifact,
        weights_sha256,
        corpus_hash: contract.corpus_hash(),
        contract,
        spec,
        row_count: records.len() as u32,
        token_vocabulary,
    })
}

pub fn register_commissioned(
    registry: &mut Registry,
    artifact: CommissionedLensArtifact,
) -> Result<LensId> {
    let lens = CommissionedLens {
        artifact: artifact.clone(),
    };
    registry.register_frozen_with_spec(lens, artifact.contract.clone(), artifact.spec)
}

pub fn register_commissioned_entity_embedding(
    registry: &mut Registry,
    artifact: CommissionedEntityEmbeddingArtifact,
) -> Result<LensId> {
    let lens = CommissionedEntityEmbeddingLens::from_artifact(&artifact)?;
    registry.register_frozen_with_spec(lens, artifact.contract.clone(), artifact.spec)
}

impl Lens for CommissionedLens {
    fn id(&self) -> LensId {
        self.artifact.lens_id
    }

    fn shape(&self) -> SlotShape {
        self.artifact.contract.shape()
    }

    fn modality(&self) -> Modality {
        self.artifact.contract.modality()
    }

    fn measure(&self, input: &Input) -> Result<SlotVector> {
        ensure_input_modality(self, input)?;
        let dim = match self.shape() {
            SlotShape::Dense(dim) => dim,
            _ => 0,
        };
        let seed = sha256_digest(&[
            &self.artifact.weights_sha256,
            input.bytes.as_slice(),
            self.artifact.lens_id.as_bytes(),
        ]);
        let data = (0..dim)
            .map(|idx| f32::from(seed[idx as usize % seed.len()]) / 255.0)
            .collect::<Vec<_>>();
        Ok(SlotVector::Dense { dim, data })
    }
}

impl CommissionedEntityEmbeddingLens {
    pub fn from_artifact(artifact: &CommissionedEntityEmbeddingArtifact) -> Result<Self> {
        Self::from_parts(
            artifact.lens_id,
            artifact.contract.clone(),
            artifact.spec.clone(),
        )
    }

    pub fn from_lens_spec(spec: &LensSpec) -> Result<Self> {
        let LensRuntime::CommissionedEntityEmbedding { .. } = &spec.runtime else {
            return Err(config_invalid(
                "LensSpec runtime is not commissioned_entity_embedding",
            ));
        };
        let contract = spec.declared_contract();
        Self::from_parts(contract.lens_id(), contract, spec.clone())
    }

    pub fn contract(&self) -> &FrozenLensContract {
        &self.contract
    }

    pub fn lens_spec(&self) -> &LensSpec {
        &self.spec
    }

    pub fn row_count(&self) -> u32 {
        self.matrix.rows
    }

    fn from_parts(id: LensId, contract: FrozenLensContract, spec: LensSpec) -> Result<Self> {
        let LensRuntime::CommissionedEntityEmbedding {
            embeddings_file,
            entity_vocab,
            dim,
        } = &spec.runtime
        else {
            return Err(config_invalid(
                "LensSpec runtime is not commissioned_entity_embedding",
            ));
        };
        if spec.modality != Modality::Text {
            return Err(config_invalid(
                "commissioned entity embedding lens must use Text modality",
            ));
        }
        if spec.output != SlotShape::Dense(*dim) {
            return Err(CalyxError::lens_dim_mismatch(format!(
                "commissioned entity embedding spec output {:?} does not match dim {dim}",
                spec.output
            )));
        }
        let actual_hash = hash_files(&[embeddings_file.clone(), entity_vocab.clone()])?;
        if actual_hash != spec.weights_sha256 {
            return Err(CalyxError::lens_frozen_violation(
                "commissioned entity embedding artifact hash does not match LensSpec",
            ));
        }
        let matrix = EntityEmbeddingMatrix::read(embeddings_file, *dim)?;
        let vocab = read_entity_vocab(entity_vocab, *dim, spec.corpus_hash)?;
        if matrix.rows as usize != vocab.entity_ids.len() {
            return Err(CalyxError::lens_dim_mismatch(format!(
                "commissioned entity embedding matrix rows {} != vocab rows {}",
                matrix.rows,
                vocab.entity_ids.len()
            )));
        }
        Ok(Self {
            id,
            contract,
            spec,
            vocab,
            matrix,
        })
    }
}

impl Lens for CommissionedEntityEmbeddingLens {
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
        ensure_input_modality(self, input)?;
        let entity_id = std::str::from_utf8(&input.bytes).map_err(|err| {
            CalyxError::lens_dim_mismatch(format!(
                "commissioned entity embedding input is not UTF-8: {err}"
            ))
        })?;
        if entity_id.trim().is_empty() || entity_id.trim() != entity_id {
            return Err(record_schema_error(
                "commissioned entity embedding input must be a non-empty exact entity id",
            ));
        }
        let Some(row) = self.vocab.entity_index(entity_id) else {
            return Err(record_schema_error(format!(
                "commissioned entity id {entity_id} is not in the frozen vocabulary"
            )));
        };
        let data = self.matrix.row(row)?;
        let vector = SlotVector::Dense {
            dim: self.matrix.dim,
            data,
        };
        self.contract.verify_vector(self.id, &vector)?;
        Ok(vector)
    }
}

#[derive(Clone, Debug)]
struct CanonicalEntityRecord {
    entity_id: String,
    corpus: Vec<u8>,
    tokens: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct EntityEmbeddingVocabFile {
    format: String,
    name: String,
    base_model: String,
    entity_ids: Vec<String>,
    token_vocabulary: Vec<String>,
    corpus_hash: String,
    output_dim: u32,
}

impl EntityEmbeddingVocabFile {
    fn entity_index(&self, entity_id: &str) -> Option<usize> {
        self.entity_ids
            .binary_search_by(|candidate| candidate.as_str().cmp(entity_id))
            .ok()
    }
}

#[derive(Clone, Debug)]
struct EntityEmbeddingMatrix {
    rows: u32,
    dim: u32,
    data: Vec<f32>,
}

impl EntityEmbeddingMatrix {
    fn read(path: &Path, expected_dim: u32) -> Result<Self> {
        let bytes = fs::read(path).map_err(|err| {
            CalyxError::lens_unreachable(format!(
                "read commissioned entity embedding matrix {} failed: {err}",
                path.display()
            ))
        })?;
        if bytes.len() < ENTITY_EMBEDDING_HEADER_LEN || &bytes[..8] != ENTITY_EMBEDDING_MAGIC {
            return Err(config_invalid(format!(
                "commissioned entity embedding matrix {} has invalid magic/header",
                path.display()
            )));
        }
        let rows = read_u32(&bytes[8..12], "matrix rows")?;
        let dim = read_u32(&bytes[12..16], "matrix dim")?;
        if rows == 0 || dim == 0 {
            return Err(CalyxError::lens_dim_mismatch(
                "commissioned entity embedding matrix rows and dim must be non-zero",
            ));
        }
        if dim != expected_dim {
            return Err(CalyxError::lens_dim_mismatch(format!(
                "commissioned entity embedding matrix dim {dim} != expected {expected_dim}"
            )));
        }
        if bytes[16] != ENTITY_EMBEDDING_DTYPE_F32 {
            return Err(config_invalid(format!(
                "commissioned entity embedding matrix dtype {} is unsupported",
                bytes[16]
            )));
        }
        let scale = read_f32(&bytes[20..24], "matrix scale")?;
        if !scale.is_finite() || scale <= 0.0 {
            return Err(CalyxError::lens_numerical_invariant(
                "commissioned entity embedding matrix scale must be finite and positive",
            ));
        }
        let value_count = rows as usize * dim as usize;
        let expected_len = ENTITY_EMBEDDING_HEADER_LEN
            .checked_add(value_count * 4)
            .ok_or_else(|| {
                CalyxError::lens_dim_mismatch("commissioned entity embedding matrix size overflow")
            })?;
        if bytes.len() != expected_len {
            return Err(CalyxError::lens_dim_mismatch(format!(
                "commissioned entity embedding matrix byte length {} != expected {expected_len}",
                bytes.len()
            )));
        }
        let mut data = Vec::with_capacity(value_count);
        for chunk in bytes[ENTITY_EMBEDDING_HEADER_LEN..].chunks_exact(4) {
            let value = read_f32(chunk, "matrix value")? * scale;
            if !value.is_finite() {
                return Err(CalyxError::lens_numerical_invariant(
                    "commissioned entity embedding matrix contains NaN or Inf",
                ));
            }
            data.push(value);
        }
        Ok(Self { rows, dim, data })
    }

    fn row(&self, row: usize) -> Result<Vec<f32>> {
        if row >= self.rows as usize {
            return Err(CalyxError::lens_dim_mismatch(format!(
                "commissioned entity embedding row {row} exceeds {} rows",
                self.rows
            )));
        }
        let dim = self.dim as usize;
        let start = row * dim;
        Ok(self.data[start..start + dim].to_vec())
    }
}

fn validate_non_empty_name(label: &str, value: &str) -> Result<()> {
    if value.trim().is_empty() || value.trim() != value {
        return Err(config_invalid(format!(
            "{label} must be non-empty and trimmed"
        )));
    }
    Ok(())
}

fn canonical_entity_records(
    records: &[CommissionedEntityRecord],
) -> Result<Vec<CanonicalEntityRecord>> {
    if records.is_empty() {
        return Err(config_invalid(
            "commissioned entity embedding requires at least one entity record",
        ));
    }
    let mut seen = BTreeSet::new();
    let mut canonical = Vec::with_capacity(records.len());
    for (index, record) in records.iter().enumerate() {
        validate_non_empty_name("commissioned entity id", &record.entity_id)?;
        if !seen.insert(record.entity_id.clone()) {
            return Err(config_invalid(format!(
                "commissioned entity id {} appears more than once",
                record.entity_id
            )));
        }
        if record.corpus.is_empty() {
            return Err(config_invalid(format!(
                "commissioned entity record {index} ({}) has empty corpus",
                record.entity_id
            )));
        }
        canonical.push(CanonicalEntityRecord {
            entity_id: record.entity_id.clone(),
            corpus: record.corpus.clone(),
            tokens: tokenize_corpus(&record.entity_id, &record.corpus)?,
        });
    }
    canonical.sort_by(|left, right| left.entity_id.cmp(&right.entity_id));
    Ok(canonical)
}

fn tokenize_corpus(entity_id: &str, corpus: &[u8]) -> Result<Vec<String>> {
    let text = std::str::from_utf8(corpus).map_err(|err| {
        config_invalid(format!(
            "commissioned entity corpus for {entity_id} is not UTF-8: {err}"
        ))
    })?;
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            current.push(ch.to_ascii_lowercase());
        } else if !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    if tokens.is_empty() {
        return Err(config_invalid(format!(
            "commissioned entity corpus for {entity_id} contains no indexable tokens"
        )));
    }
    Ok(tokens)
}

fn token_vocabulary(records: &[CanonicalEntityRecord], output_dim: u32) -> Result<Vec<String>> {
    let mut tokens = BTreeSet::new();
    for record in records {
        tokens.extend(record.tokens.iter().cloned());
    }
    if tokens.len() > output_dim as usize {
        return Err(CalyxError::lens_dim_mismatch(format!(
            "commissioned entity embedding output_dim {output_dim} cannot hold {} corpus tokens; increase output_dim",
            tokens.len()
        )));
    }
    Ok(tokens.into_iter().collect())
}

fn document_frequency(records: &[CanonicalEntityRecord]) -> BTreeMap<String, usize> {
    let mut frequency = BTreeMap::new();
    for record in records {
        let unique = record.tokens.iter().cloned().collect::<BTreeSet<_>>();
        for token in unique {
            *frequency.entry(token).or_insert(0) += 1;
        }
    }
    frequency
}

fn entity_vector(
    record: &CanonicalEntityRecord,
    output_dim: u32,
    token_index: &BTreeMap<&str, usize>,
    document_frequency: &BTreeMap<String, usize>,
    document_count: usize,
) -> Result<Vec<f32>> {
    let mut counts = BTreeMap::<&str, usize>::new();
    for token in &record.tokens {
        *counts.entry(token.as_str()).or_insert(0) += 1;
    }
    let mut data = vec![0.0_f32; output_dim as usize];
    for (token, count) in counts {
        let Some(index) = token_index.get(token).copied() else {
            return Err(config_invalid(format!(
                "commissioned entity token {token} missing from vocabulary"
            )));
        };
        let df = *document_frequency.get(token).unwrap_or(&0) as f64;
        let idf = (((document_count as f64) + 1.0) / (df + 1.0)).ln() + 1.0;
        data[index] = (count as f64 * idf) as f32;
    }
    normalize_unit(&mut data)?;
    Ok(data)
}

fn write_entity_matrix(path: &Path, dim: u32, vectors: &[Vec<f32>]) -> Result<()> {
    if vectors.is_empty() || dim == 0 {
        return Err(CalyxError::lens_dim_mismatch(
            "commissioned entity embedding matrix rows and dim must be non-zero",
        ));
    }
    let mut bytes = Vec::with_capacity(
        ENTITY_EMBEDDING_HEADER_LEN + vectors.len() * dim as usize * std::mem::size_of::<f32>(),
    );
    bytes.extend_from_slice(ENTITY_EMBEDDING_MAGIC);
    bytes.extend_from_slice(&(vectors.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&dim.to_le_bytes());
    bytes.push(ENTITY_EMBEDDING_DTYPE_F32);
    bytes.extend_from_slice(&[0, 0, 0]);
    bytes.extend_from_slice(&1.0_f32.to_le_bytes());
    for row in vectors {
        if row.len() != dim as usize {
            return Err(CalyxError::lens_dim_mismatch(format!(
                "commissioned entity embedding row dim {} != expected {dim}",
                row.len()
            )));
        }
        for value in row {
            if !value.is_finite() {
                return Err(CalyxError::lens_numerical_invariant(
                    "commissioned entity embedding row contains NaN or Inf",
                ));
            }
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    fs::write(path, bytes).map_err(|err| {
        CalyxError::lens_unreachable(format!(
            "write commissioned entity embedding matrix {} failed: {err}",
            path.display()
        ))
    })
}

fn read_entity_vocab(
    path: &Path,
    expected_dim: u32,
    expected_corpus_hash: [u8; 32],
) -> Result<EntityEmbeddingVocabFile> {
    let bytes = fs::read(path).map_err(|err| {
        CalyxError::lens_unreachable(format!(
            "read commissioned entity vocab {} failed: {err}",
            path.display()
        ))
    })?;
    let vocab = serde_json::from_slice::<EntityEmbeddingVocabFile>(&bytes)
        .map_err(|err| config_invalid(format!("decode commissioned entity vocab failed: {err}")))?;
    if vocab.format != ENTITY_EMBEDDING_FORMAT {
        return Err(config_invalid(format!(
            "commissioned entity vocab format {} is unsupported",
            vocab.format
        )));
    }
    if vocab.output_dim != expected_dim {
        return Err(CalyxError::lens_dim_mismatch(format!(
            "commissioned entity vocab output_dim {} != expected {expected_dim}",
            vocab.output_dim
        )));
    }
    if vocab.corpus_hash != hex32(&expected_corpus_hash) {
        return Err(CalyxError::lens_frozen_violation(
            "commissioned entity vocab corpus hash does not match LensSpec",
        ));
    }
    if vocab.entity_ids.is_empty() {
        return Err(config_invalid(
            "commissioned entity vocab must contain at least one entity id",
        ));
    }
    let mut sorted = vocab.entity_ids.clone();
    sorted.sort();
    sorted.dedup();
    if sorted != vocab.entity_ids {
        return Err(config_invalid(
            "commissioned entity vocab entity ids must be unique and sorted",
        ));
    }
    if vocab.token_vocabulary.len() > expected_dim as usize {
        return Err(CalyxError::lens_dim_mismatch(format!(
            "commissioned entity vocab token count {} exceeds output dim {expected_dim}",
            vocab.token_vocabulary.len()
        )));
    }
    Ok(vocab)
}

pub(crate) fn validate_commissioned_entity_embedding_artifacts(
    embeddings_file: &Path,
    entity_vocab: &Path,
    expected_dim: u32,
    expected_corpus_hash: [u8; 32],
) -> Result<()> {
    let matrix = EntityEmbeddingMatrix::read(embeddings_file, expected_dim)?;
    let vocab = read_entity_vocab(entity_vocab, expected_dim, expected_corpus_hash)?;
    if matrix.rows as usize != vocab.entity_ids.len() {
        return Err(CalyxError::lens_dim_mismatch(format!(
            "commissioned entity embedding matrix rows {} != vocab rows {}",
            matrix.rows,
            vocab.entity_ids.len()
        )));
    }
    Ok(())
}

fn read_u32(bytes: &[u8], field: &str) -> Result<u32> {
    if bytes.len() != 4 {
        return Err(config_invalid(format!(
            "commissioned entity embedding {field} field has {} bytes, expected 4",
            bytes.len()
        )));
    }
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_f32(bytes: &[u8], field: &str) -> Result<f32> {
    if bytes.len() != 4 {
        return Err(config_invalid(format!(
            "commissioned entity embedding {field} field has {} bytes, expected 4",
            bytes.len()
        )));
    }
    Ok(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn config_invalid(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: "CALYX_LENS_CONFIG_INVALID",
        message: message.into(),
        remediation: "fix commissioned entity embedding request or artifacts",
    }
}

fn record_schema_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "fix the structured entity id or recommission the frozen entity vocabulary",
    }
}

fn hex32(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
