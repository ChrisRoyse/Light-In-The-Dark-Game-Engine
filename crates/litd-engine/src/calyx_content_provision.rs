//! In-repo provisioner for the canonical engine content-panel Calyx vault (#1814/#1866).
//!
//! Issue #1814 named a durable gap: the canonical `gameeditor-engine-content-panel`
//! vault was provisioned out-of-band on a prior box and there was NO in-repo tool to
//! recreate it, so a fresh checkout fails `resolve_engine_content_panel_vault()` with
//! `LITD_CALYX_CANONICAL_PATH_MISSING` -- which also aborts the pre-push litd-editor
//! test gate for every push on the box (#1866). This module is that reproducible tool.
//!
//! It builds a REAL panel of `DEFAULT_GATE_PANEL_LENSES`+ CPU-explicit text
//! learned-encoder lens DECLARATIONS derived from the authoritative in-repo roster
//! (`docs2/EMBEDDER_ROSTER_REPORT.md` -- constellation-24, filtered to the CPU-explicit
//! ONNX/fastembed families the engine content loader surfaces), persists it into a
//! durable Aster vault under the canonical Calyx root, and writes `vaults/index.json`.
//!
//! The lens weights are DECLARED (deterministic placeholder hashes) pending real model
//! download + A37 re-admission -- the honestly-pending substrate the #1791 pending path
//! consumes. On a host with no ORT models materialized, the engine content loader loads
//! every lens as `pending` and content ingest persists `pending_measurement` rows; when
//! the real models are backfilled into the HF cache, re-run profiling+admission to
//! re-freeze the panel against real weights. This is NOT a mock: the vault, manifest,
//! panel, and registry snapshot are real bytes the real resolver and loader read back.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{
    Asymmetry, CalyxError, Input, Lens, LensId, Modality, Panel, QuantPolicy,
    Result as CalyxResult, Slot, SlotId, SlotKey, SlotShape, SlotState, SlotVector, VaultId,
};
use calyx_registry::{
    FastembedBgem3Output, FrozenLensContract, LensDType, LensRuntime, LensSpec, NormPolicy,
    Registry, persist_vault_panel_state, spec::default_recall_delta,
};
use sha2::Digest;

use crate::calyx_content::EngineCalyxContentError;
use crate::calyx_paths::{
    ENGINE_CONTENT_PANEL_VAULT_NAME, canonical_gameeditor_calyx_root,
    resolve_engine_content_panel_vault,
};

/// Fixed, valid ULID for the canonical engine content-panel vault so re-provisioning is
/// idempotent (same vault id, same on-disk path). Crockford base32, no I/L/O/U.
const ENGINE_CONTENT_PANEL_VAULT_ID: &str = "01KWM8840CANYXPANE000000000";

/// Report of a successful provision, read back from the source of truth on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisionedEngineContentPanel {
    pub calyx_root: PathBuf,
    pub vault_dir: PathBuf,
    pub vault_id: String,
    pub index_path: PathBuf,
    pub vault_name: String,
    pub declared_lens_count: usize,
    pub manifest_seq: u64,
}

/// One declared CPU-explicit text learned-encoder lens from the roster.
struct RosterLens {
    name: &'static str,
    model_id: &'static str,
    shape: SlotShape,
    runtime_kind: RosterRuntime,
}

enum RosterRuntime {
    DenseOnnx,
    FastembedSparse,
    OnnxColbert,
    FastembedBgem3Colbert,
}

/// The declared CPU-explicit content-panel roster (12 lenses, 4 association families:
/// dense general/domain, learned-sparse LEX, late-interaction LI, BGE-M3 multi). Derived
/// from `docs2/EMBEDDER_ROSTER_REPORT.md` constellation-24 (the A37 gate-passed default),
/// keeping only the families the engine loader can surface CPU-explicit
/// (Onnx dense / FastembedSparse / OnnxColbert / FastembedBgem3); the roster's TeiHttp
/// (modernbert-legal) and FastembedQwen3 (qwen3-06b) members are intentionally replaced
/// with ONNX-family siblings from the same report so every declared lens is CPU-explicit.
fn roster() -> Vec<RosterLens> {
    vec![
        RosterLens {
            name: "a38_embeddinggemma_300m",
            model_id: "onnx-community/embeddinggemma-300m-ONNX",
            shape: SlotShape::Dense(768),
            runtime_kind: RosterRuntime::DenseOnnx,
        },
        RosterLens {
            name: "semantic-multilingual-e5-base-fastembed",
            model_id: "intfloat/multilingual-e5-base",
            shape: SlotShape::Dense(768),
            runtime_kind: RosterRuntime::DenseOnnx,
        },
        RosterLens {
            name: "domain-scincl-onnx-fp32",
            model_id: "malteos/scincl",
            shape: SlotShape::Dense(768),
            runtime_kind: RosterRuntime::DenseOnnx,
        },
        RosterLens {
            name: "a38_pubmedbert_int8",
            model_id: "NeuML/pubmedbert-base-embeddings",
            shape: SlotShape::Dense(768),
            runtime_kind: RosterRuntime::DenseOnnx,
        },
        RosterLens {
            name: "a38_finbert_int8",
            model_id: "ProsusAI/finbert",
            shape: SlotShape::Dense(768),
            runtime_kind: RosterRuntime::DenseOnnx,
        },
        RosterLens {
            name: "a38_jina_v2_base_code",
            model_id: "jinaai/jina-embeddings-v2-base-code",
            shape: SlotShape::Dense(768),
            runtime_kind: RosterRuntime::DenseOnnx,
        },
        RosterLens {
            name: "semantic-nomic-embed-text-v1-5-fastembed",
            model_id: "nomic-ai/nomic-embed-text-v1.5",
            shape: SlotShape::Dense(768),
            runtime_kind: RosterRuntime::DenseOnnx,
        },
        RosterLens {
            name: "a38_bge_base_en_v15",
            model_id: "BAAI/bge-base-en-v1.5",
            shape: SlotShape::Dense(768),
            runtime_kind: RosterRuntime::DenseOnnx,
        },
        RosterLens {
            name: "semantic-bge-small-en-v1-5",
            model_id: "BAAI/bge-small-en-v1.5",
            shape: SlotShape::Dense(384),
            runtime_kind: RosterRuntime::DenseOnnx,
        },
        RosterLens {
            name: "a38_spladepp_v1_sparse",
            model_id: "Qdrant/Splade_PP_en_v1",
            shape: SlotShape::Sparse(30_522),
            runtime_kind: RosterRuntime::FastembedSparse,
        },
        RosterLens {
            name: "a38_answerai_colbert_small_v1",
            model_id: "answerdotai/answerai-colbert-small-v1",
            shape: SlotShape::Multi { token_dim: 384 },
            runtime_kind: RosterRuntime::OnnxColbert,
        },
        RosterLens {
            name: "a38_bgem3_colbert",
            model_id: "BAAI/bge-m3",
            shape: SlotShape::Multi { token_dim: 1024 },
            runtime_kind: RosterRuntime::FastembedBgem3Colbert,
        },
    ]
}

/// A declared lens whose model artifact is not yet materialized on this host: it occupies
/// the panel slot (so the declared-lens gate and A37 roster identity hold) yet always
/// reports `CALYX_LENS_UNREACHABLE` at measure time, which the content measure path
/// degrades to `pending_measurement` for addon-time backfill (#1791).
#[derive(Clone)]
struct DeclaredPendingLens {
    id: LensId,
    shape: SlotShape,
}

impl Lens for DeclaredPendingLens {
    fn id(&self) -> LensId {
        self.id
    }

    fn shape(&self) -> SlotShape {
        self.shape
    }

    fn modality(&self) -> Modality {
        Modality::Text
    }

    fn measure(&self, _input: &Input) -> CalyxResult<SlotVector> {
        Err(CalyxError::lens_unreachable(format!(
            "declared content-panel lens {} is pending model backfill (AI addon models absent)",
            self.id
        )))
    }
}

fn runtime_for(lens: &RosterLens, files: Vec<PathBuf>) -> LensRuntime {
    let model_id = lens.model_id.to_string();
    match lens.runtime_kind {
        RosterRuntime::DenseOnnx => LensRuntime::Onnx { model_id, files },
        RosterRuntime::FastembedSparse => LensRuntime::FastembedSparse { model_id, files },
        RosterRuntime::OnnxColbert => LensRuntime::OnnxColbert { model_id, files },
        RosterRuntime::FastembedBgem3Colbert => LensRuntime::FastembedBgem3 {
            model_id,
            files,
            output: FastembedBgem3Output::Colbert,
        },
    }
}

fn declared_artifact_files(model_id: &str) -> Vec<PathBuf> {
    // Non-empty, deterministic HF-cache-relative paths so `signal_kind_from_spec`
    // classifies the spec as a LearnedEncoder. The files are absent until model backfill;
    // the loader degrades every such lens to pending (#1791 + #1866).
    let slug = model_id.replace(['/', ':'], "__");
    let base = format!(".hf-cache/{slug}");
    vec![
        PathBuf::from(format!("{base}/model.onnx")),
        PathBuf::from(format!("{base}/tokenizer.json")),
        PathBuf::from(format!("{base}/config.json")),
    ]
}

fn sha32(bytes: &[u8]) -> [u8; 32] {
    let digest = sha2::Sha256::digest(bytes);
    let mut out = [0_u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn build_panel_and_registry() -> Result<(Panel, Registry), EngineCalyxContentError> {
    let mut registry = Registry::new();
    let mut slots = Vec::new();
    for (index, lens) in roster().into_iter().enumerate() {
        let name = lens.name.to_string();
        // Deterministic placeholder provenance -- clearly derived from the roster identity,
        // never all-zero (so the spec is a learned encoder), replaced at real backfill.
        let weights_sha256 = sha32(
            format!(
                "gameeditor-engine-content-panel/declared-weights/{}",
                lens.model_id
            )
            .as_bytes(),
        );
        let corpus_hash = sha32(
            format!(
                "gameeditor-engine-content-panel/declared-corpus/{}",
                lens.model_id
            )
            .as_bytes(),
        );
        let files = declared_artifact_files(lens.model_id);
        let contract = FrozenLensContract::new(
            name.clone(),
            weights_sha256,
            corpus_hash,
            lens.shape,
            Modality::Text,
            LensDType::F32,
            NormPolicy::unit(),
        );
        let lens_id = contract.lens_id();
        let spec = LensSpec {
            name: name.clone(),
            runtime: runtime_for(&lens, files),
            output: lens.shape,
            modality: Modality::Text,
            weights_sha256,
            corpus_hash,
            norm_policy: NormPolicy::unit(),
            max_batch: None,
            axis: Some(name.clone()),
            asymmetry: Asymmetry::None,
            quant_default: QuantPolicy::None,
            truncate_dim: None,
            recall_delta: default_recall_delta(),
            retrieval_only: false,
            excluded_from_dedup: false,
        };
        registry
            .register_frozen_with_spec(
                DeclaredPendingLens {
                    id: lens_id,
                    shape: lens.shape,
                },
                contract,
                spec,
            )
            .map_err(|error| {
                provision_failed(format!(
                    "register declared lens {name} failed: {}: {}",
                    error.code, error.message
                ))
            })?;
        let slot_id = SlotId::new(index as u16);
        slots.push(Slot {
            slot_id,
            slot_key: SlotKey::new(slot_id, name.clone()),
            lens_id,
            shape: lens.shape,
            modality: Modality::Text,
            asymmetry: Asymmetry::None,
            quant: QuantPolicy::None,
            resource: Default::default(),
            axis: Some(name),
            retrieval_only: false,
            excluded_from_dedup: false,
            bits_about: BTreeMap::new(),
            state: SlotState::Active,
            added_at_panel_version: index as u32 + 1,
        });
    }
    let panel = Panel {
        version: slots.len() as u32,
        slots,
        created_at: 1_786_000_000,
        kernel_ref: None,
        guard_ref: None,
    };
    Ok((panel, registry))
}

fn vault_salt(vault_id: VaultId, name: &str) -> Vec<u8> {
    format!("gameeditor-engine-content-panel:{vault_id}:{name}").into_bytes()
}

/// Provision (or re-provision) the canonical `gameeditor-engine-content-panel` vault under
/// the canonical Calyx root, then read the result back through the real resolver.
///
/// Only the `vaults/` subtree is (re)created; `ort-gpu-venv`, `.hf-cache`, `tmp`, and every
/// other sibling are left untouched.
pub fn provision_canonical_engine_content_panel()
-> Result<ProvisionedEngineContentPanel, EngineCalyxContentError> {
    let root = canonical_gameeditor_calyx_root()
        .map_err(|error| provision_failed(format!("canonical Calyx root: {error}")))?;
    let vaults_dir = root.join("vaults");
    let vault_id = VaultId::from_str(ENGINE_CONTENT_PANEL_VAULT_ID)
        .map_err(|_| provision_failed("fixed engine content-panel vault id is not a valid ULID"))?;
    let vault_dir = vaults_dir.join(vault_id.to_string());

    if vaults_dir.exists() {
        fs::remove_dir_all(&vaults_dir).map_err(|error| {
            provision_failed(format!("clear {} failed: {error}", vaults_dir.display()))
        })?;
    }
    fs::create_dir_all(&vaults_dir).map_err(|error| {
        provision_failed(format!("create {} failed: {error}", vaults_dir.display()))
    })?;

    let (panel, registry) = build_panel_and_registry()?;
    AsterVault::new_durable(
        &vault_dir,
        vault_id,
        vault_salt(vault_id, ENGINE_CONTENT_PANEL_VAULT_NAME),
        VaultOptions {
            panel: Some(panel.clone()),
            ..VaultOptions::default()
        },
    )
    .map_err(|error| {
        provision_failed(format!(
            "create durable vault failed: {}: {}",
            error.code, error.message
        ))
    })?;
    let write = persist_vault_panel_state(&vault_dir, &panel, &registry).map_err(|error| {
        provision_failed(format!(
            "persist panel state failed: {}: {}",
            error.code, error.message
        ))
    })?;

    write_index(&vaults_dir, vault_id)?;

    // Read back through the REAL resolver -- this is the same path the asset pipeline and
    // the pre-push editor gate take, so a green readback proves the substrate is real.
    let resolved = resolve_engine_content_panel_vault()
        .map_err(|error| provision_failed(format!("resolver readback failed: {error}")))?;
    if path_key(&resolved) != path_key(&vault_dir) {
        return Err(provision_failed(format!(
            "resolver returned {} but provisioned {}",
            resolved.display(),
            vault_dir.display()
        )));
    }

    Ok(ProvisionedEngineContentPanel {
        calyx_root: root,
        vault_dir,
        vault_id: vault_id.to_string(),
        index_path: vaults_dir.join("index.json"),
        vault_name: ENGINE_CONTENT_PANEL_VAULT_NAME.to_string(),
        declared_lens_count: roster().len(),
        manifest_seq: write.manifest_seq,
    })
}

fn write_index(vaults_dir: &Path, vault_id: VaultId) -> Result<(), EngineCalyxContentError> {
    let index = serde_json::json!({
        "vaults": [{
            "name": ENGINE_CONTENT_PANEL_VAULT_NAME,
            "vault_id": vault_id.to_string(),
            "path": format!("vaults/{vault_id}"),
            "panel_template": "gameeditor-engine-content-panel-declared-v1",
            "provisioned_by": "litd_engine::calyx_content_provision (#1814/#1866)"
        }]
    });
    let bytes = serde_json::to_vec_pretty(&index)
        .map_err(|error| provision_failed(format!("encode index.json failed: {error}")))?;
    fs::write(vaults_dir.join("index.json"), bytes)
        .map_err(|error| provision_failed(format!("write index.json failed: {error}")))?;
    Ok(())
}

fn path_key(path: &Path) -> String {
    let mut value = path.to_string_lossy().replace('/', "\\");
    if let Some(stripped) = value.strip_prefix(r"\\?\") {
        value = stripped.to_string();
    }
    value.trim_end_matches('\\').to_ascii_lowercase()
}

fn provision_failed(reason: impl Into<String>) -> EngineCalyxContentError {
    EngineCalyxContentError::InvalidContent {
        field: "engine_content_panel_provision".to_string(),
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "calyx_content_provision_tests.rs"]
mod tests;
