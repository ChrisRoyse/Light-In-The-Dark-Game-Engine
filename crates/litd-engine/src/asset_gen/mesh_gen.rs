//! 2D -> 3D mesh generation model and the pluggable generator trait (#790).
//!
//! A [`MeshGenerator`] turns a concept-art silhouette into a triangle [`MeshData`]. The reference
//! implementation ([`super::mesh_gen_local::SilhouetteExtrudeGenerator`]) is deterministic and
//! local. A neural backend runs on the 5090 dev box behind the same trait: MIT-licensed TRELLIS /
//! TRELLIS.2 or Apache-2.0 InstantMesh (both permissive per #1073, both export GLB), invoked as a
//! local subprocess whose GLB output is imported into a [`MeshData`] and QA-gated identically. No
//! paid hosted image->3D service is wired (#1717); Hunyuan3D is recorded as licence-blocked for
//! shipping (its community licence excludes EU/UK/KR commercial sales).

use litd_hash::sha256_hex;
use serde::{Deserialize, Serialize};

use super::{concept_art::GeneratedImage, glb_writer, AssetGenError};

/// A triangle mesh: parallel position/normal/uv arrays plus a triangle index list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

impl MeshData {
    pub fn new() -> Self {
        Self {
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
        }
    }

    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Append one vertex, returning its index.
    pub fn push_vertex(&mut self, position: [f32; 3], normal: [f32; 3], uv: [f32; 2]) -> u32 {
        let index = self.positions.len() as u32;
        self.positions.push(position);
        self.normals.push(normal);
        self.uvs.push(uv);
        index
    }

    /// Append a triangle by vertex index.
    pub fn push_triangle(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend_from_slice(&[a, b, c]);
    }

    /// Encode this mesh as binary glTF.
    pub fn to_glb(&self, name: &str) -> Result<Vec<u8>, AssetGenError> {
        glb_writer::write_glb(name, &self.positions, &self.normals, &self.uvs, &self.indices)
            .map_err(|reason| AssetGenError::GeneratorOutput {
                generator: "glb_writer".to_string(),
                reason,
            })
    }
}

impl Default for MeshData {
    fn default() -> Self {
        Self::new()
    }
}

/// Parameters controlling the image->mesh conversion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshGenRequest {
    pub mesh_id: String,
    /// Silhouette sampling grid edge (NxN cells). Higher preserves more detail (and more risk of
    /// thin-feature "strap" artifacts that QA must catch).
    pub grid_resolution: u32,
    /// Extrusion depth in mesh units (front/back face separation).
    pub extrude_depth_milli: u32,
    /// Alpha value at or above which a source pixel counts as subject (0..=255).
    pub alpha_threshold: u8,
    /// Morphological closing radius applied to the silhouette before extrusion. 0 = faithful (may
    /// preserve straps); the QA retry pass raises this to remove thin features.
    pub close_radius: u32,
}

impl MeshGenRequest {
    /// A faithful default: high grid, no smoothing (so hard inputs surface at QA).
    pub fn faithful(mesh_id: impl Into<String>) -> Self {
        Self {
            mesh_id: mesh_id.into(),
            grid_resolution: 48,
            extrude_depth_milli: 300,
            alpha_threshold: 128,
            close_radius: 0,
        }
    }

    pub fn extrude_depth(&self) -> f32 {
        self.extrude_depth_milli as f32 / 1000.0
    }

    pub fn validate(&self) -> Result<(), AssetGenError> {
        if self.mesh_id.trim().is_empty() {
            return super::invalid_request("mesh_id", "mesh id must be non-empty");
        }
        if !(4..=512).contains(&self.grid_resolution) {
            return super::invalid_request(
                "grid_resolution",
                format!("must be within 4..=512, got {}", self.grid_resolution),
            );
        }
        if self.extrude_depth_milli == 0 {
            return super::invalid_request("extrude_depth_milli", "extrude depth must be positive");
        }
        Ok(())
    }
}

/// A pluggable image->mesh generator.
pub trait MeshGenerator {
    fn name(&self) -> &str;

    /// Convert `image`'s silhouette into a mesh per `request`.
    fn generate(
        &self,
        request: &MeshGenRequest,
        image: &GeneratedImage,
    ) -> Result<MeshData, AssetGenError>;
}

/// A finished, QA-passed, shippable mesh artifact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneratedMeshArtifact {
    pub mesh_id: String,
    pub mesh: MeshData,
    pub glb: Vec<u8>,
    pub glb_sha256: String,
    pub source_image_sha256: String,
}

impl GeneratedMeshArtifact {
    /// Build the artifact from a passing mesh, encoding + hashing the GLB.
    pub fn build(
        mesh_id: &str,
        mesh: MeshData,
        source_image_sha256: &str,
    ) -> Result<Self, AssetGenError> {
        let glb = mesh.to_glb(mesh_id)?;
        let glb_sha256 = sha256_hex(&glb);
        Ok(Self {
            mesh_id: mesh_id.to_string(),
            mesh,
            glb,
            glb_sha256,
            source_image_sha256: source_image_sha256.to_string(),
        })
    }
}
