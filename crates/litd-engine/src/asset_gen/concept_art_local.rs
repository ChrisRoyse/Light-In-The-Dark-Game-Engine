//! Deterministic, zero-dependency reference concept-art generator (#789).
//!
//! This is the FREE + LOCAL reference implementation of [`ConceptArtGenerator`]. It draws a
//! prompt-derived subject silhouette (a small set of metaballs) over a transparent background,
//! filled with a prompt-hashed colour gradient. It has three jobs:
//!
//! 1. Prove the intake + provenance framework end-to-end with a *real* locally generated image,
//!    headless, with zero paid services (#1717).
//! 2. Emit a subject with a clean alpha silhouette so the image->mesh stage (#790) has something
//!    to extrude.
//! 3. Be byte-for-byte deterministic (same request -> same pixels) for the runtime freeze
//!    contract (#725) and for reproducible FSV.
//!
//! The high-fidelity path (local Stable Diffusion / Flux, #1745) is a drop-in `impl` of the same
//! trait; nothing downstream knows or cares which generator produced the pixels.

use litd_hash::sha256_hex;

use super::{
    ASSET_GEN_TOOL_VERSION,
    concept_art::{
        ConceptArtGenerator, ConceptArtProvenance, ConceptArtRequest, ContentPolicy, GeneratedImage,
        GeneratorKind,
    },
    AssetGenError,
};

/// The deterministic reference generator. Holds a content policy so a disallowed prompt is refused
/// loudly before any pixels are produced.
#[derive(Debug, Clone, Default)]
pub struct DeterministicLocalGenerator {
    policy: ContentPolicy,
}

impl DeterministicLocalGenerator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_policy(policy: ContentPolicy) -> Self {
        Self { policy }
    }
}

impl ConceptArtGenerator for DeterministicLocalGenerator {
    fn kind(&self) -> GeneratorKind {
        GeneratorKind::DeterministicLocal
    }

    fn generate(
        &self,
        request: &ConceptArtRequest,
        generated_at_unix: i64,
    ) -> Result<GeneratedImage, AssetGenError> {
        request.validate()?;
        self.policy.enforce(request)?;

        let seed = derive_seed(request);
        let mut rng = SplitMix64::new(seed);
        let blobs = build_blobs(&mut rng, request.width, request.height);
        let (hue_a, hue_b) = (rng.next_unit(), rng.next_unit());

        let (w, h) = (request.width as usize, request.height as usize);
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let field = metaball_field(&blobs, x as f32, y as f32);
                let idx = (y * w + x) * 4;
                if field >= 1.0 {
                    // Interior: a smooth prompt-hashed gradient, fully opaque.
                    let t = (x as f32 / w as f32 + y as f32 / h as f32) * 0.5;
                    let hue = hue_a + (hue_b - hue_a) * t;
                    let shade = (0.55 + 0.45 * (field - 1.0).min(1.0)).min(1.0);
                    let [r, g, b] = hsv_to_rgb(hue, 0.7, shade);
                    rgba[idx] = r;
                    rgba[idx + 1] = g;
                    rgba[idx + 2] = b;
                    rgba[idx + 3] = 255;
                }
                // Exterior stays transparent (alpha 0) -> the mesh stage reads this silhouette.
            }
        }

        let provenance = ConceptArtProvenance {
            prompt: request.prompt.clone(),
            negative_prompt: request.negative_prompt.clone(),
            seed: request.seed,
            model_id: request.model_id.clone(),
            generator_kind: self.kind(),
            tool_version: ASSET_GEN_TOOL_VERSION.to_string(),
            generated_at_unix,
        };
        GeneratedImage::from_rgba(request.width, request.height, rgba, provenance)
    }
}

/// A metaball: centre `(cx, cy)` with squared influence radius `r2`.
struct Blob {
    cx: f32,
    cy: f32,
    r2: f32,
}

fn metaball_field(blobs: &[Blob], x: f32, y: f32) -> f32 {
    blobs
        .iter()
        .map(|blob| {
            let dx = x - blob.cx;
            let dy = y - blob.cy;
            blob.r2 / (dx * dx + dy * dy + 1.0)
        })
        .sum()
}

/// Build a connected subject: one large central blob plus a few smaller prompt-derived satellites,
/// all biased toward the centre so the silhouette is a single solid mass suitable for extrusion.
fn build_blobs(rng: &mut SplitMix64, width: u32, height: u32) -> Vec<Blob> {
    let (w, h) = (width as f32, height as f32);
    let base = (w.min(h)) * 0.28;
    let mut blobs = vec![Blob {
        cx: w * 0.5,
        cy: h * 0.5,
        r2: base * base,
    }];
    let satellites = 2 + (rng.next_u64() % 3) as usize;
    for _ in 0..satellites {
        let angle = rng.next_unit() * std::f32::consts::TAU;
        let dist = (0.12 + 0.18 * rng.next_unit()) * w.min(h);
        let radius = base * (0.35 + 0.35 * rng.next_unit());
        blobs.push(Blob {
            cx: w * 0.5 + angle.cos() * dist,
            cy: h * 0.5 + angle.sin() * dist,
            r2: radius * radius,
        });
    }
    blobs
}

fn derive_seed(request: &ConceptArtRequest) -> u64 {
    let material = format!(
        "{}|{}|{}|{}",
        request.prompt, request.negative_prompt, request.seed, request.model_id
    );
    let hex = sha256_hex(material.as_bytes());
    // Fold the first 16 hex chars (8 bytes) into a u64 seed.
    u64::from_str_radix(&hex[..16], 16).unwrap_or(request.seed)
}

/// SplitMix64: a tiny, well-distributed deterministic PRNG (public-domain algorithm by
/// Steele/Lea/Flood). No external RNG crate needed.
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Next value in `[0, 1)`.
    fn next_unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// HSV (h in `[0,1)`, s/v in `[0,1]`) to 8-bit RGB. Small self-contained helper.
fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h = (h.fract() + 1.0).fract() * 6.0;
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [
        (((r + m) * 255.0).round()).clamp(0.0, 255.0) as u8,
        (((g + m) * 255.0).round()).clamp(0.0, 255.0) as u8,
        (((b + m) * 255.0).round()).clamp(0.0, 255.0) as u8,
    ]
}
