//! Mesh QA + retry orchestration for the image->mesh stage (#790).
//!
//! The operator video flagged that high-detail props (a thin strap) confuse the mesher and get
//! silently shipped broken. This module is the gate that prevents that: it inspects each generated
//! mesh both structurally (degenerate triangles, non-manifold edges, watertightness — analysed by
//! welded position, since the extruder emits unwelded quads) and at the silhouette level (thin
//! "strap" features), then either ships a clean mesh, repairs a marginal one via a cleanup retry,
//! or flags an unrecoverable one for human review WITHOUT shipping it.

use serde::{Deserialize, Serialize};

use super::{
    concept_art::GeneratedImage,
    mesh_gen::{GeneratedMeshArtifact, MeshData, MeshGenRequest, MeshGenerator},
    mesh_gen_local::{SilhouetteExtrudeGenerator, SilhouetteGrid},
    AssetGenError,
};

/// Structural health of a triangle mesh.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuralReport {
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub degenerate_triangles: usize,
    pub boundary_edges: usize,
    pub non_manifold_edges: usize,
    pub watertight: bool,
}

/// Silhouette-level health: how much of the subject is thin "strap" material.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SilhouetteReport {
    pub occupied_cells: usize,
    pub total_cells: usize,
    pub occupied_ratio: f32,
    pub thin_feature_cells: usize,
    pub thin_feature_ratio: f32,
}

/// The QA verdict for one attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum QaVerdict {
    /// Clean; safe to ship.
    Pass,
    /// Marginal; a cleanup retry should be attempted before shipping.
    NeedsReview { reasons: Vec<String> },
    /// Unrecoverable; must be flagged for human review, never shipped.
    Reject { reasons: Vec<String> },
}

impl QaVerdict {
    pub fn is_pass(&self) -> bool {
        matches!(self, Self::Pass)
    }

    pub fn reasons(&self) -> Vec<String> {
        match self {
            Self::Pass => Vec::new(),
            Self::NeedsReview { reasons } | Self::Reject { reasons } => reasons.clone(),
        }
    }
}

/// One QA attempt (a generation at a given cleanup radius plus its verdict).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshQaAttempt {
    pub close_radius: u32,
    pub silhouette: SilhouetteReport,
    pub structural: Option<StructuralReport>,
    pub verdict: QaVerdict,
}

/// The outcome of the full QA pipeline: every attempt, and either a shipped artifact or a flag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshPipelineOutcome {
    pub mesh_id: String,
    pub attempts: Vec<MeshQaAttempt>,
    pub shipped: Option<GeneratedMeshArtifact>,
    pub flagged_for_qa: bool,
}

impl MeshPipelineOutcome {
    /// The shipped artifact, or a loud [`AssetGenError::MeshFlaggedForQa`] if it was flagged.
    pub fn require_shipped(&self) -> Result<&GeneratedMeshArtifact, AssetGenError> {
        self.shipped
            .as_ref()
            .ok_or_else(|| AssetGenError::MeshFlaggedForQa {
                mesh_id: self.mesh_id.clone(),
                reasons: self
                    .attempts
                    .last()
                    .map(|a| a.verdict.reasons().join("; "))
                    .unwrap_or_else(|| "no attempts".to_string()),
            })
    }
}

/// Thresholds controlling QA verdicts and retry behaviour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshQaConfig {
    /// Fraction of subject cells that may be thin before the mesh needs review.
    pub thin_feature_threshold: f32,
    /// Minimum fraction of the grid the subject must occupy to be viable.
    pub min_occupied_ratio: f32,
    /// Maximum morphological-closing radius the cleanup retry will escalate to.
    pub max_close_radius: u32,
}

impl Default for MeshQaConfig {
    fn default() -> Self {
        Self {
            thin_feature_threshold: 0.20,
            min_occupied_ratio: 0.02,
            max_close_radius: 2,
        }
    }
}

/// Run the full generate -> QA -> (retry) -> ship-or-flag pipeline for the silhouette extruder.
pub fn run_silhouette_mesh_pipeline(
    generator: &SilhouetteExtrudeGenerator,
    base_request: &MeshGenRequest,
    image: &GeneratedImage,
    config: &MeshQaConfig,
) -> Result<MeshPipelineOutcome, AssetGenError> {
    base_request.validate()?;
    let mut attempts = Vec::new();

    for radius in base_request.close_radius..=config.max_close_radius {
        let mut request = base_request.clone();
        request.close_radius = radius;

        let grid = generator.sample_grid(&request, image)?;
        let silhouette = analyze_silhouette(&grid);

        if grid.occupied_count() == 0 {
            attempts.push(MeshQaAttempt {
                close_radius: radius,
                silhouette,
                structural: None,
                verdict: QaVerdict::Reject {
                    reasons: vec!["silhouette destroyed: no subject cells remain".to_string()],
                },
            });
            continue;
        }

        let mesh = generator.generate(&request, image)?;
        let structural = analyze_mesh(&mesh);
        let verdict = decide(&silhouette, &structural, config);
        let pass = verdict.is_pass();
        attempts.push(MeshQaAttempt {
            close_radius: radius,
            silhouette,
            structural: Some(structural),
            verdict,
        });

        if pass {
            let artifact =
                GeneratedMeshArtifact::build(&base_request.mesh_id, mesh, &image.bytes_sha256)?;
            return Ok(MeshPipelineOutcome {
                mesh_id: base_request.mesh_id.clone(),
                attempts,
                shipped: Some(artifact),
                flagged_for_qa: false,
            });
        }
    }

    // Exhausted all cleanup attempts without a clean mesh: flag, do not ship.
    Ok(MeshPipelineOutcome {
        mesh_id: base_request.mesh_id.clone(),
        attempts,
        shipped: None,
        flagged_for_qa: true,
    })
}

/// Analyse a mesh's structural health. Edges are keyed by welded (quantised) position so the
/// extruder's unwelded coincident quad vertices merge and shared edges read as manifold.
pub fn analyze_mesh(mesh: &MeshData) -> StructuralReport {
    use std::collections::HashMap;

    let mut degenerate = 0usize;
    let mut edge_use: HashMap<(QuantPoint, QuantPoint), u32> = HashMap::new();

    for tri in mesh.indices.chunks_exact(3) {
        let p = [
            mesh.positions[tri[0] as usize],
            mesh.positions[tri[1] as usize],
            mesh.positions[tri[2] as usize],
        ];
        if triangle_area(p[0], p[1], p[2]) <= 1e-9 {
            degenerate += 1;
        }
        let q = [quantize(p[0]), quantize(p[1]), quantize(p[2])];
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let key = edge_key(q[a], q[b]);
            *edge_use.entry(key).or_insert(0) += 1;
        }
    }

    let boundary_edges = edge_use.values().filter(|&&c| c == 1).count();
    let non_manifold_edges = edge_use.values().filter(|&&c| c > 2).count();
    StructuralReport {
        vertex_count: mesh.vertex_count(),
        triangle_count: mesh.triangle_count(),
        degenerate_triangles: degenerate,
        boundary_edges,
        non_manifold_edges,
        watertight: boundary_edges == 0 && non_manifold_edges == 0,
    }
}

/// Analyse a silhouette for thin "strap" features. A cell is thin if it is 1-cell-wide along
/// either axis: it has NO occupied neighbour on one whole axis (both horizontal neighbours empty,
/// or both vertical neighbours empty). This catches single-cell-wide straps in either orientation,
/// isolated cells, and 1-cell nubs, while treating any 2+-cell-wide body as solid. A straight
/// 1-wide arm's interior cells have two collinear neighbours but zero on the perpendicular axis,
/// so the naive "<=1 neighbour" test would miss them; the per-axis test does not.
pub fn analyze_silhouette(grid: &SilhouetteGrid) -> SilhouetteReport {
    let occupied_cells = grid.occupied_count();
    let total_cells = grid.cells.len();
    let mut thin = 0usize;
    for gy in 0..grid.height as i64 {
        for gx in 0..grid.width as i64 {
            if !grid.occupied(gx, gy) {
                continue;
            }
            let horizontal =
                grid.occupied(gx - 1, gy) as u8 + grid.occupied(gx + 1, gy) as u8;
            let vertical = grid.occupied(gx, gy - 1) as u8 + grid.occupied(gx, gy + 1) as u8;
            if horizontal == 0 || vertical == 0 {
                thin += 1;
            }
        }
    }
    let occupied_ratio = ratio(occupied_cells, total_cells);
    let thin_feature_ratio = ratio(thin, occupied_cells);
    SilhouetteReport {
        occupied_cells,
        total_cells,
        occupied_ratio,
        thin_feature_cells: thin,
        thin_feature_ratio,
    }
}

fn decide(
    silhouette: &SilhouetteReport,
    structural: &StructuralReport,
    config: &MeshQaConfig,
) -> QaVerdict {
    let mut reject = Vec::new();
    if structural.degenerate_triangles > 0 {
        reject.push(format!(
            "{} degenerate triangles",
            structural.degenerate_triangles
        ));
    }
    if structural.non_manifold_edges > 0 {
        reject.push(format!(
            "{} non-manifold edges",
            structural.non_manifold_edges
        ));
    }
    if !structural.watertight {
        reject.push(format!("not watertight ({} open edges)", structural.boundary_edges));
    }
    if silhouette.occupied_ratio < config.min_occupied_ratio {
        reject.push(format!(
            "subject too small: {:.3} < {:.3} of grid",
            silhouette.occupied_ratio, config.min_occupied_ratio
        ));
    }
    if !reject.is_empty() {
        return QaVerdict::Reject { reasons: reject };
    }
    if silhouette.thin_feature_ratio > config.thin_feature_threshold {
        return QaVerdict::NeedsReview {
            reasons: vec![format!(
                "thin-feature ratio {:.3} exceeds {:.3} (strap risk)",
                silhouette.thin_feature_ratio, config.thin_feature_threshold
            )],
        };
    }
    QaVerdict::Pass
}

type QuantPoint = (i64, i64, i64);

fn quantize(p: [f32; 3]) -> QuantPoint {
    let q = |v: f32| (v * 100_000.0).round() as i64;
    (q(p[0]), q(p[1]), q(p[2]))
}

fn edge_key(a: QuantPoint, b: QuantPoint) -> (QuantPoint, QuantPoint) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

fn triangle_area(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let cross = [
        ab[1] * ac[2] - ab[2] * ac[1],
        ab[2] * ac[0] - ab[0] * ac[2],
        ab[0] * ac[1] - ab[1] * ac[0],
    ];
    0.5 * (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt()
}

fn ratio(num: usize, den: usize) -> f32 {
    if den == 0 {
        0.0
    } else {
        num as f32 / den as f32
    }
}
