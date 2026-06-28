use crate::EngineError;

use super::{EditorWorldSceneMetrics, EditorWorldVertex, world_error};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorWorldSceneMetadata {
    pub scene_name: String,
    pub source_id: String,
    pub source_path: String,
    pub dependency_count: u32,
    pub material_count: u32,
    pub texture_count: u32,
    pub image_count: u32,
    pub base_color_texture_source_path: String,
    pub base_color_texture_width: u32,
    pub base_color_texture_height: u32,
    pub base_color_texture_bytes: u32,
    pub normal_texture_source_path: String,
    pub normal_texture_width: u32,
    pub normal_texture_height: u32,
    pub normal_texture_bytes: u32,
    pub metallic_roughness_texture_source_path: String,
    pub metallic_roughness_texture_width: u32,
    pub metallic_roughness_texture_height: u32,
    pub metallic_roughness_texture_bytes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorWorldTextureData {
    pub label: String,
    pub source_path: String,
    pub width: u32,
    pub height: u32,
    pub rgba8: Vec<u8>,
}

impl EditorWorldTextureData {
    pub fn new(
        label: impl Into<String>,
        source_path: impl Into<String>,
        width: u32,
        height: u32,
        rgba8: Vec<u8>,
    ) -> Result<Self, EngineError> {
        let label = label.into();
        let source_path = source_path.into();
        if label.trim().is_empty() || source_path.trim().is_empty() {
            return world_error(
                "editor_world_texture",
                "texture label and source_path must be non-empty",
            );
        }
        if width == 0 || height == 0 {
            return world_error(
                "editor_world_texture",
                "texture dimensions must be non-zero",
            );
        }
        let expected_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| EngineError::EditorWorldRendererInvalidConfig {
                field: "editor_world_texture".to_string(),
                reason: "texture dimensions overflow rgba8 byte count".to_string(),
            })?;
        if rgba8.len() != expected_len {
            return world_error(
                "editor_world_texture",
                format!(
                    "rgba8 byte count {} does not match {width}x{height}x4={expected_len}",
                    rgba8.len()
                ),
            );
        }
        Ok(Self {
            label,
            source_path,
            width,
            height,
            rgba8,
        })
    }
}

pub struct EditorWorldSceneBuffers {
    metadata: EditorWorldSceneMetadata,
    pub(super) vertices: Vec<EditorWorldVertex>,
    pub(super) indices: Vec<u32>,
    pub(super) mesh_primitives: u32,
    pub(super) base_color_texture: EditorWorldTextureData,
    pub(super) normal_texture: EditorWorldTextureData,
    pub(super) metallic_roughness_texture: EditorWorldTextureData,
}

impl EditorWorldSceneBuffers {
    pub fn new(
        scene_name: impl Into<String>,
        source_id: impl Into<String>,
        source_path: impl Into<String>,
        dependency_count: u32,
        material_count: u32,
        texture_count: u32,
        image_count: u32,
        vertices: Vec<EditorWorldVertex>,
        indices: Vec<u32>,
        mesh_primitives: u32,
        base_color_texture: EditorWorldTextureData,
        normal_texture: EditorWorldTextureData,
        metallic_roughness_texture: EditorWorldTextureData,
    ) -> Result<Self, crate::EngineError> {
        let base_color_texture_bytes = texture_byte_count(&base_color_texture)?;
        let normal_texture_bytes = texture_byte_count(&normal_texture)?;
        let metallic_roughness_texture_bytes = texture_byte_count(&metallic_roughness_texture)?;
        let scene = Self {
            metadata: EditorWorldSceneMetadata {
                scene_name: scene_name.into(),
                source_id: source_id.into(),
                source_path: source_path.into(),
                dependency_count,
                material_count,
                texture_count,
                image_count,
                base_color_texture_source_path: base_color_texture.source_path.clone(),
                base_color_texture_width: base_color_texture.width,
                base_color_texture_height: base_color_texture.height,
                base_color_texture_bytes,
                normal_texture_source_path: normal_texture.source_path.clone(),
                normal_texture_width: normal_texture.width,
                normal_texture_height: normal_texture.height,
                normal_texture_bytes,
                metallic_roughness_texture_source_path: metallic_roughness_texture
                    .source_path
                    .clone(),
                metallic_roughness_texture_width: metallic_roughness_texture.width,
                metallic_roughness_texture_height: metallic_roughness_texture.height,
                metallic_roughness_texture_bytes,
            },
            vertices,
            indices,
            mesh_primitives,
            base_color_texture,
            normal_texture,
            metallic_roughness_texture,
        };
        scene.metrics()?;
        if scene.metadata.scene_name.trim().is_empty() || scene.metadata.source_id.trim().is_empty()
        {
            return world_error("scene_source", "scene_name and source_id must be non-empty");
        }
        Ok(scene)
    }

    pub(super) fn metrics(&self) -> Result<EditorWorldSceneMetrics, EngineError> {
        if self.vertices.is_empty() || self.indices.is_empty() || self.indices.len() % 3 != 0 {
            return world_error(
                "reference_scene",
                "mesh buffers must contain indexed triangles",
            );
        }
        Ok(EditorWorldSceneMetrics {
            vertex_count: self.vertices.len() as u32,
            index_count: self.indices.len() as u32,
            triangle_count: (self.indices.len() / 3) as u32,
            mesh_primitives: self.mesh_primitives,
        })
    }

    pub(super) fn metadata(&self) -> EditorWorldSceneMetadata {
        self.metadata.clone()
    }

    pub(super) fn base_color_texture(&self) -> &EditorWorldTextureData {
        &self.base_color_texture
    }

    pub(super) fn normal_texture(&self) -> &EditorWorldTextureData {
        &self.normal_texture
    }

    pub(super) fn metallic_roughness_texture(&self) -> &EditorWorldTextureData {
        &self.metallic_roughness_texture
    }
}

fn texture_byte_count(texture: &EditorWorldTextureData) -> Result<u32, EngineError> {
    u32::try_from(texture.rgba8.len()).map_err(|_| EngineError::EditorWorldRendererInvalidConfig {
        field: "editor_world_texture".to_string(),
        reason: format!(
            "{} texture byte count exceeds u32 evidence range",
            texture.source_path
        ),
    })
}
