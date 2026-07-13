//! Deterministic reference image->mesh generator: silhouette extrusion (#790).
//!
//! Samples a concept-art alpha silhouette into an occupancy grid, optionally closes it
//! morphologically (the QA retry pass raises the closing radius to remove thin "strap" features),
//! then extrudes: a front face at `+depth/2`, a back face at `-depth/2`, and side walls along every
//! silhouette boundary edge, producing a closed (watertight) solid. Deterministic and local; a
//! neural backend (TRELLIS / InstantMesh) plugs in behind the same [`MeshGenerator`] trait.

use serde::{Deserialize, Serialize};

use super::{
    concept_art::GeneratedImage,
    mesh_gen::{MeshData, MeshGenRequest, MeshGenerator},
    AssetGenError,
};

/// A boolean occupancy grid sampled from a silhouette. `cells[y * width + x]` is true where the
/// subject is present.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SilhouetteGrid {
    pub width: u32,
    pub height: u32,
    pub cells: Vec<bool>,
}

impl SilhouetteGrid {
    pub fn occupied(&self, x: i64, y: i64) -> bool {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            return false;
        }
        self.cells[y as usize * self.width as usize + x as usize]
    }

    pub fn occupied_count(&self) -> usize {
        self.cells.iter().filter(|c| **c).count()
    }

    /// Morphological closing (dilate then erode) by `radius` using a square structuring element.
    /// Fills thin gaps and removes single-cell straps, which is exactly the high-detail failure
    /// the QA retry targets.
    pub fn closed(&self, radius: u32) -> SilhouetteGrid {
        if radius == 0 {
            return self.clone();
        }
        self.dilate(radius).erode(radius)
    }

    fn dilate(&self, radius: u32) -> SilhouetteGrid {
        self.morph(radius, false)
    }

    fn erode(&self, radius: u32) -> SilhouetteGrid {
        self.morph(radius, true)
    }

    fn morph(&self, radius: u32, erode: bool) -> SilhouetteGrid {
        let r = radius as i64;
        let mut cells = vec![false; self.cells.len()];
        for y in 0..self.height as i64 {
            for x in 0..self.width as i64 {
                // Erode: cell survives only if ALL neighbours occupied. Dilate: cell set if ANY.
                let mut result = erode;
                'kernel: for dy in -r..=r {
                    for dx in -r..=r {
                        let sample = self.occupied(x + dx, y + dy);
                        if erode && !sample {
                            result = false;
                            break 'kernel;
                        }
                        if !erode && sample {
                            result = true;
                            break 'kernel;
                        }
                    }
                }
                cells[y as usize * self.width as usize + x as usize] = result;
            }
        }
        SilhouetteGrid {
            width: self.width,
            height: self.height,
            cells,
        }
    }
}

/// The reference image->mesh generator.
#[derive(Debug, Clone, Default)]
pub struct SilhouetteExtrudeGenerator;

impl SilhouetteExtrudeGenerator {
    pub fn new() -> Self {
        Self
    }

    /// Sample the (already-closed) occupancy grid this generator will extrude for `request`.
    /// Exposed so QA can analyse the silhouette for thin-feature "strap" artifacts.
    pub fn sample_grid(
        &self,
        request: &MeshGenRequest,
        image: &GeneratedImage,
    ) -> Result<SilhouetteGrid, AssetGenError> {
        request.validate()?;
        let n = request.grid_resolution;
        let mut cells = vec![false; (n * n) as usize];
        for gy in 0..n {
            for gx in 0..n {
                // Map grid cell centre to source pixel and sample alpha.
                let px = ((gx as f32 + 0.5) / n as f32 * image.width as f32) as u32;
                let py = ((gy as f32 + 0.5) / n as f32 * image.height as f32) as u32;
                let alpha = image.alpha_at(px.min(image.width - 1), py.min(image.height - 1));
                cells[(gy * n + gx) as usize] = alpha >= request.alpha_threshold;
            }
        }
        let grid = SilhouetteGrid {
            width: n,
            height: n,
            cells,
        };
        Ok(grid.closed(request.close_radius))
    }
}

impl MeshGenerator for SilhouetteExtrudeGenerator {
    fn name(&self) -> &str {
        "silhouette_extrude"
    }

    fn generate(
        &self,
        request: &MeshGenRequest,
        image: &GeneratedImage,
    ) -> Result<MeshData, AssetGenError> {
        let grid = self.sample_grid(request, image)?;
        if grid.occupied_count() == 0 {
            return Err(AssetGenError::GeneratorOutput {
                generator: self.name().to_string(),
                reason: "silhouette is empty; no subject to extrude".to_string(),
            });
        }
        Ok(extrude(&grid, request.extrude_depth()))
    }
}

/// Extrude an occupancy grid into a closed solid.
fn extrude(grid: &SilhouetteGrid, depth: f32) -> MeshData {
    let mut mesh = MeshData::new();
    let (n, half) = (grid.width, depth * 0.5);
    let cell = 1.0 / n as f32;
    // World position of grid cell corner (gx, gy). X in [-0.5, 0.5]; Y flipped so image top is +Y.
    let corner = |gx: i64, gy: i64| -> [f32; 2] {
        [gx as f32 * cell - 0.5, 0.5 - gy as f32 * cell]
    };
    for gy in 0..n as i64 {
        for gx in 0..n as i64 {
            if !grid.occupied(gx, gy) {
                continue;
            }
            let c00 = corner(gx, gy);
            let c10 = corner(gx + 1, gy);
            let c11 = corner(gx + 1, gy + 1);
            let c01 = corner(gx, gy + 1);
            let u = (gx as f32 + 0.5) / n as f32;
            let v = (gy as f32 + 0.5) / n as f32;

            // Front face (+Z), CCW when viewed from +Z.
            add_quad(
                &mut mesh,
                [
                    [c00[0], c00[1], half],
                    [c10[0], c10[1], half],
                    [c11[0], c11[1], half],
                    [c01[0], c01[1], half],
                ],
                [0.0, 0.0, 1.0],
                [u, v],
            );
            // Back face (-Z), reversed winding.
            add_quad(
                &mut mesh,
                [
                    [c01[0], c01[1], -half],
                    [c11[0], c11[1], -half],
                    [c10[0], c10[1], -half],
                    [c00[0], c00[1], -half],
                ],
                [0.0, 0.0, -1.0],
                [u, v],
            );

            // Side walls along boundary edges (neighbour not occupied).
            add_boundary_walls(&mut mesh, grid, gx, gy, half, [u, v]);
        }
    }
    mesh
}

fn add_boundary_walls(
    mesh: &mut MeshData,
    grid: &SilhouetteGrid,
    gx: i64,
    gy: i64,
    half: f32,
    uv: [f32; 2],
) {
    let cell = 1.0 / grid.width as f32;
    let corner = |cx: i64, cy: i64| -> [f32; 2] { [cx as f32 * cell - 0.5, 0.5 - cy as f32 * cell] };
    // (neighbour dx, dy, edge corner a, edge corner b, outward normal xy)
    let edges = [
        (-1i64, 0i64, (gx, gy + 1), (gx, gy), [-1.0f32, 0.0]),
        (1, 0, (gx + 1, gy), (gx + 1, gy + 1), [1.0, 0.0]),
        (0, -1, (gx, gy), (gx + 1, gy), [0.0, 1.0]),
        (0, 1, (gx + 1, gy + 1), (gx, gy + 1), [0.0, -1.0]),
    ];
    for (dx, dy, a, b, normal) in edges {
        if grid.occupied(gx + dx, gy + dy) {
            continue;
        }
        let ca = corner(a.0, a.1);
        let cb = corner(b.0, b.1);
        add_quad(
            mesh,
            [
                [ca[0], ca[1], half],
                [cb[0], cb[1], half],
                [cb[0], cb[1], -half],
                [ca[0], ca[1], -half],
            ],
            [normal[0], normal[1], 0.0],
            uv,
        );
    }
}

fn add_quad(mesh: &mut MeshData, corners: [[f32; 3]; 4], normal: [f32; 3], uv: [f32; 2]) {
    let a = mesh.push_vertex(corners[0], normal, uv);
    let b = mesh.push_vertex(corners[1], normal, uv);
    let c = mesh.push_vertex(corners[2], normal, uv);
    let d = mesh.push_vertex(corners[3], normal, uv);
    mesh.push_triangle(a, b, c);
    mesh.push_triangle(a, c, d);
}
