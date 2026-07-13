//! AI asset-generation pipeline front half (epic #782).
//!
//! This module hosts the FREE / LOCAL, zero-paid (#1717) asset-generation framework:
//!
//! * `#789` concept-art generation intake + versioning + provenance
//!   ([`concept_art`], [`concept_art_local`], [`concept_art_intake`]).
//! * `#790` 2D -> 3D mesh generation with QA + retry for high-detail failures
//!   ([`mesh_gen`], [`mesh_gen_local`], [`mesh_qa`], [`glb_writer`]).
//! * `#791` auto-texture / PBR material of the generated mesh ([`auto_material`]).
//!
//! # Doctrine
//!
//! Every generator is a *pluggable trait implementation*. The reference implementation
//! shipped here ([`concept_art_local::DeterministicLocalGenerator`],
//! [`mesh_gen_local::SilhouetteExtrudeGenerator`]) is a pure-Rust, deterministic,
//! zero-dependency generator: it needs no GPU, no network, no paid service, and produces
//! byte-for-byte identical output for identical input. That makes the whole intake +
//! provenance + QA framework fully verifiable headless (FSV #800) while leaving the
//! high-fidelity neural backend (local Stable Diffusion / Flux for 2D per #1745, and
//! MIT-licensed TRELLIS / Apache-2.0 InstantMesh for image->3D) as a drop-in `impl` behind
//! the same trait. No paid API is ever wired: per #1717, if a stage has no viable free
//! local model it is documented and left partial, never replaced with a hosted paid call.
//!
//! Determinism matters for the runtime contract (#725): generation is authoring-time; the
//! runtime only ever loads the frozen, content-addressed, fingerprinted asset bytes.

pub mod auto_material;
pub mod concept_art;
pub mod concept_art_intake;
pub mod concept_art_local;
pub mod glb_writer;
pub mod mesh_gen;
pub mod mesh_gen_local;
pub mod mesh_qa;
pub mod png_encode;

#[cfg(test)]
mod tests;

/// Version tag stamped into every provenance record produced by this framework. Bump when the
/// provenance schema or the reference generator's pixel/vertex output changes, so a readback can
/// prove which generator revision authored an asset.
pub const ASSET_GEN_TOOL_VERSION: &str = "litd.asset_gen.v1";

/// Structured, loud failure for every stage of the generation pipeline. No stage ever silently
/// falls back or returns a placeholder: a bad prompt, a policy refusal, a duplicate, or an
/// unshippable mesh each surface as a distinct, actionable error (doctrine: NO silent fallbacks).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AssetGenError {
    /// A request field was empty, out of range, or otherwise malformed.
    #[error("asset-gen field {field} is invalid: {reason}")]
    InvalidRequest { field: String, reason: String },
    /// The content policy refused the prompt. Carries the offending term so the refusal is
    /// provable and auditable (#789 NSFW/refusal edge case), never a silent empty image.
    #[error("asset-gen refused prompt: policy term {term:?} is disallowed")]
    RefusedContent { term: String },
    /// A generator produced bytes that fail an internal invariant (e.g. wrong buffer length).
    #[error("asset-gen generator {generator} produced invalid output: {reason}")]
    GeneratorOutput { generator: String, reason: String },
    /// Exact-duplicate intake was rejected (fail-loud dedup, #789 dup edge case). The caller is
    /// told which existing version already holds these exact bytes.
    #[error(
        "asset-gen duplicate: bytes {bytes_sha256} already stored as {asset_id} v{version}"
    )]
    DuplicateAsset {
        asset_id: String,
        version: u32,
        bytes_sha256: String,
    },
    /// A generated mesh failed QA and could not be repaired; it is flagged for human review and
    /// explicitly NOT shipped (#790 strap problem). Carries the QA reasons.
    #[error("asset-gen mesh {mesh_id} failed QA and was flagged, not shipped: {reasons}")]
    MeshFlaggedForQa { mesh_id: String, reasons: String },
    /// A PBR material or one of its maps violated an engine constraint (#791 invalid maps fail
    /// loud). Wraps the underlying [`crate::EngineError`] rendered as text (it is not `Eq`).
    #[error("asset-gen material invalid: {0}")]
    MaterialInvalid(String),
    /// The Calyx-backed provenance/version store failed.
    #[error("asset-gen store failure: {0}")]
    Store(String),
}

impl AssetGenError {
    /// Short stable code for the error class, for structured logs / dashboards.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidRequest { .. } => "ASSET-GEN-INVALID-REQUEST",
            Self::RefusedContent { .. } => "ASSET-GEN-REFUSED-CONTENT",
            Self::GeneratorOutput { .. } => "ASSET-GEN-GENERATOR-OUTPUT",
            Self::DuplicateAsset { .. } => "ASSET-GEN-DUPLICATE-ASSET",
            Self::MeshFlaggedForQa { .. } => "ASSET-GEN-MESH-FLAGGED-QA",
            Self::MaterialInvalid(_) => "ASSET-GEN-MATERIAL-INVALID",
            Self::Store(_) => "ASSET-GEN-STORE",
        }
    }
}

/// Helper to build an [`AssetGenError::InvalidRequest`] result.
pub(crate) fn invalid_request<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, AssetGenError> {
    Err(AssetGenError::InvalidRequest {
        field: field.into(),
        reason: reason.into(),
    })
}
