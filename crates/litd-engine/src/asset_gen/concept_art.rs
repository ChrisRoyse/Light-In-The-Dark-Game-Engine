//! Concept-art generation request/provenance model and the pluggable generator trait (#789).

use litd_hash::sha256_hex;
use serde::{Deserialize, Serialize};

use super::{AssetGenError, invalid_request};

/// Which generator authored an asset. Records the *provenance of the pixels*, so a readback can
/// prove whether an asset came from the free deterministic reference generator or a local neural
/// model (SD/Flux #1745). Hosted paid generators are intentionally NOT part of the shipping path
/// (#1717) but the variant exists so provenance stays honest if one is ever used at authoring time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GeneratorKind {
    /// Pure-Rust, deterministic, zero-dependency reference generator (free + local).
    DeterministicLocal,
    /// Local Stable Diffusion weights via a local runner (free + local, #1745).
    StableDiffusionLocal,
    /// Local Flux weights via a local runner (free + local, #1745).
    FluxLocal,
}

impl GeneratorKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DeterministicLocal => "deterministic_local",
            Self::StableDiffusionLocal => "stable_diffusion_local",
            Self::FluxLocal => "flux_local",
        }
    }

    /// Every supported generator runs locally and free. The framework refuses to model a paid
    /// hosted generator as shippable provenance (#1717).
    pub const fn is_local(self) -> bool {
        true
    }
}

/// Smallest edge length a concept-art canvas may request, in pixels.
pub const MIN_CANVAS: u32 = 16;
/// Largest edge length a concept-art canvas may request, in pixels.
pub const MAX_CANVAS: u32 = 4096;

/// A concept-art generation request. The `seed` makes generation reproducible; identical requests
/// to a deterministic generator yield identical pixels (runtime freeze contract #725).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConceptArtRequest {
    pub prompt: String,
    #[serde(default)]
    pub negative_prompt: String,
    pub seed: u64,
    pub width: u32,
    pub height: u32,
    pub model_id: String,
}

impl ConceptArtRequest {
    /// Build a square request with an empty negative prompt.
    pub fn square(
        prompt: impl Into<String>,
        model_id: impl Into<String>,
        seed: u64,
        edge: u32,
    ) -> Self {
        Self {
            prompt: prompt.into(),
            negative_prompt: String::new(),
            seed,
            width: edge,
            height: edge,
            model_id: model_id.into(),
        }
    }

    /// Validate the request shape. A blank prompt is the #789 "bad prompt" edge case and fails
    /// loud rather than producing a placeholder image.
    pub fn validate(&self) -> Result<(), AssetGenError> {
        if self.prompt.trim().is_empty() {
            return invalid_request("prompt", "prompt must be non-empty");
        }
        if self.model_id.trim().is_empty() {
            return invalid_request("model_id", "model_id must be non-empty");
        }
        for (field, value) in [("width", self.width), ("height", self.height)] {
            if !(MIN_CANVAS..=MAX_CANVAS).contains(&value) {
                return invalid_request(
                    field,
                    format!("{field} must be within {MIN_CANVAS}..={MAX_CANVAS}, got {value}"),
                );
            }
        }
        Ok(())
    }
}

/// Full provenance stamped onto a generated image: prompt, model, seed, timestamp, and the tool
/// revision (#789 requires prompt/model/seed/ts). Serialized into the Calyx provenance record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConceptArtProvenance {
    pub prompt: String,
    pub negative_prompt: String,
    pub seed: u64,
    pub model_id: String,
    pub generator_kind: GeneratorKind,
    pub tool_version: String,
    pub generated_at_unix: i64,
}

/// A generated image plus its provenance and content hash. `rgba` is the raw raster; `png` is the
/// spec-valid encoding of the same pixels; `bytes_sha256` content-addresses the PNG bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub png: Vec<u8>,
    pub bytes_sha256: String,
    pub provenance: ConceptArtProvenance,
}

impl GeneratedImage {
    /// Assemble a [`GeneratedImage`] from raw pixels, encoding the PNG and computing the content
    /// hash. Fails loud if the raster length does not match the declared dimensions.
    pub fn from_rgba(
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        provenance: ConceptArtProvenance,
    ) -> Result<Self, AssetGenError> {
        let png = super::png_encode::encode_rgba_png(width, height, &rgba).map_err(|reason| {
            AssetGenError::GeneratorOutput {
                generator: provenance.generator_kind.as_str().to_string(),
                reason,
            }
        })?;
        let bytes_sha256 = sha256_hex(&png);
        Ok(Self {
            width,
            height,
            rgba,
            png,
            bytes_sha256,
            provenance,
        })
    }

    /// Sample the alpha channel at pixel `(x, y)` (0 for out of bounds). Used by the image->mesh
    /// stage to read the subject silhouette.
    pub fn alpha_at(&self, x: u32, y: u32) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        let idx = (y as usize * self.width as usize + x as usize) * 4 + 3;
        self.rgba.get(idx).copied().unwrap_or(0)
    }
}

/// A pluggable concept-art generator. The reference implementation is deterministic and local; a
/// neural backend (SD/Flux) implements the same trait behind the same intake + provenance path.
pub trait ConceptArtGenerator {
    fn kind(&self) -> GeneratorKind;

    /// Generate an image for `request`, stamping `generated_at_unix` into provenance. The
    /// timestamp is an explicit parameter (not a hidden clock) so FSV runs stay reproducible.
    fn generate(
        &self,
        request: &ConceptArtRequest,
        generated_at_unix: i64,
    ) -> Result<GeneratedImage, AssetGenError>;
}

/// A blocklist-based content policy. Real deployments swap a richer classifier; the contract is
/// only that a refusal is *loud and provable*, never a silent blank image (#789 refusal edge case).
#[derive(Debug, Clone)]
pub struct ContentPolicy {
    disallowed_terms: Vec<String>,
}

impl Default for ContentPolicy {
    fn default() -> Self {
        Self {
            disallowed_terms: ["nsfw", "explicit-gore", "real-person-likeness"]
                .into_iter()
                .map(str::to_string)
                .collect(),
        }
    }
}

impl ContentPolicy {
    pub fn new(disallowed_terms: impl IntoIterator<Item = String>) -> Self {
        Self {
            disallowed_terms: disallowed_terms.into_iter().collect(),
        }
    }

    /// Refuse the request if the prompt (case-insensitive) contains any disallowed term.
    pub fn enforce(&self, request: &ConceptArtRequest) -> Result<(), AssetGenError> {
        let haystack = format!("{} {}", request.prompt, request.negative_prompt).to_lowercase();
        for term in &self.disallowed_terms {
            let needle = term.to_lowercase();
            if haystack.contains(needle.as_str()) {
                return Err(AssetGenError::RefusedContent { term: term.clone() });
            }
        }
        Ok(())
    }
}
