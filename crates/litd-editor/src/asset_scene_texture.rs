use litd_engine::{EngineError, render::editor_world::EditorWorldTextureData};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PbrTextureRole {
    BaseColor,
    Normal,
    MetallicRoughness,
}

impl PbrTextureRole {
    fn field(self) -> &'static str {
        match self {
            Self::BaseColor => "base_color_texture",
            Self::Normal => "normal_texture",
            Self::MetallicRoughness => "metallic_roughness_texture",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::BaseColor => "gltf_base_color",
            Self::Normal => "gltf_normal",
            Self::MetallicRoughness => "gltf_metallic_roughness",
        }
    }

    fn human_name(self) -> &'static str {
        match self {
            Self::BaseColor => "baseColorTexture",
            Self::Normal => "normalTexture",
            Self::MetallicRoughness => "metallicRoughnessTexture",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GltfTextureRef {
    pub texture_index: usize,
    pub image_index: usize,
    pub source_relative_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PbrTextureSetRef {
    pub base_color: GltfTextureRef,
    pub normal: GltfTextureRef,
    pub metallic_roughness: GltfTextureRef,
}

pub(super) struct ImportedPbrTextureSet {
    pub base_color: EditorWorldTextureData,
    pub normal: EditorWorldTextureData,
    pub metallic_roughness: EditorWorldTextureData,
}

pub(super) fn require_pbr_texture_set_ref(
    material: &gltf::Material<'_>,
    scene_source_relative_path: &str,
) -> Result<PbrTextureSetRef, EngineError> {
    let pbr = material.pbr_metallic_roughness();
    let base_color = pbr.base_color_texture().ok_or_else(|| {
        missing_texture(
            PbrTextureRole::BaseColor,
            "mesh primitive material is missing a PBR baseColorTexture",
        )
    })?;
    let normal = material.normal_texture().ok_or_else(|| {
        missing_texture(
            PbrTextureRole::Normal,
            "mesh primitive material is missing a tangent-space normalTexture",
        )
    })?;
    let metallic_roughness = pbr.metallic_roughness_texture().ok_or_else(|| {
        missing_texture(
            PbrTextureRole::MetallicRoughness,
            "mesh primitive material is missing a PBR metallicRoughnessTexture",
        )
    })?;
    Ok(PbrTextureSetRef {
        base_color: texture_ref(base_color.texture(), scene_source_relative_path),
        normal: texture_ref(normal.texture(), scene_source_relative_path),
        metallic_roughness: texture_ref(metallic_roughness.texture(), scene_source_relative_path),
    })
}

pub(super) fn imported_pbr_textures(
    texture_set: &PbrTextureSetRef,
    images: &[gltf::image::Data],
) -> Result<ImportedPbrTextureSet, EngineError> {
    Ok(ImportedPbrTextureSet {
        base_color: imported_texture(PbrTextureRole::BaseColor, &texture_set.base_color, images)?,
        normal: imported_texture(PbrTextureRole::Normal, &texture_set.normal, images)?,
        metallic_roughness: imported_texture(
            PbrTextureRole::MetallicRoughness,
            &texture_set.metallic_roughness,
            images,
        )?,
    })
}

fn imported_texture(
    role: PbrTextureRole,
    texture_ref: &GltfTextureRef,
    images: &[gltf::image::Data],
) -> Result<EditorWorldTextureData, EngineError> {
    let image =
        images
            .get(texture_ref.image_index)
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: format!("editor.asset_scene.gltf.{}.image", role.field()),
                reason: format!(
                    "{} references missing imported image {}",
                    role.human_name(),
                    texture_ref.image_index
                ),
            })?;
    let rgba8 = rgba8_pixels(role, image, &texture_ref.source_relative_path)?;
    EditorWorldTextureData::new(
        role.label(),
        texture_ref.source_relative_path.clone(),
        image.width,
        image.height,
        rgba8,
    )
    .map_err(|error| EngineError::UiRenderInvalidConfig {
        field: format!("editor.asset_scene.gltf.{}", role.field()),
        reason: error.to_string(),
    })
}

fn rgba8_pixels(
    role: PbrTextureRole,
    image: &gltf::image::Data,
    source_relative_path: &str,
) -> Result<Vec<u8>, EngineError> {
    let pixel_count = (image.width as usize)
        .checked_mul(image.height as usize)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: format!("editor.asset_scene.gltf.{}.size", role.field()),
            reason: format!("{source_relative_path} dimensions overflow pixel count"),
        })?;
    match image.format {
        gltf::image::Format::R8G8B8A8 => {
            let expected = rgba8_len(role, source_relative_path, pixel_count)?;
            if image.pixels.len() != expected {
                return invalid_texture_bytes(
                    role,
                    source_relative_path,
                    image.pixels.len(),
                    expected,
                );
            }
            Ok(image.pixels.clone())
        }
        gltf::image::Format::R8G8B8 => {
            let expected = rgb8_len(role, source_relative_path, pixel_count)?;
            if image.pixels.len() != expected {
                return invalid_texture_bytes(
                    role,
                    source_relative_path,
                    image.pixels.len(),
                    expected,
                );
            }
            let mut rgba8 = Vec::with_capacity(pixel_count * 4);
            for rgb in image.pixels.chunks_exact(3) {
                rgba8.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
            Ok(rgba8)
        }
        format => Err(EngineError::UiRenderInvalidConfig {
            field: format!("editor.asset_scene.gltf.{}.format", role.field()),
            reason: format!(
                "{source_relative_path} uses unsupported {} format {format:?}",
                role.human_name()
            ),
        }),
    }
}

fn rgba8_len(
    role: PbrTextureRole,
    source_relative_path: &str,
    pixel_count: usize,
) -> Result<usize, EngineError> {
    pixel_count
        .checked_mul(4)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: format!("editor.asset_scene.gltf.{}.size", role.field()),
            reason: format!("{source_relative_path} dimensions overflow rgba8 byte count"),
        })
}

fn rgb8_len(
    role: PbrTextureRole,
    source_relative_path: &str,
    pixel_count: usize,
) -> Result<usize, EngineError> {
    pixel_count
        .checked_mul(3)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: format!("editor.asset_scene.gltf.{}.size", role.field()),
            reason: format!("{source_relative_path} dimensions overflow rgb8 byte count"),
        })
}

fn invalid_texture_bytes<T>(
    role: PbrTextureRole,
    source_relative_path: &str,
    actual: usize,
    expected: usize,
) -> Result<T, EngineError> {
    Err(EngineError::UiRenderInvalidConfig {
        field: format!("editor.asset_scene.gltf.{}.bytes", role.field()),
        reason: format!(
            "{source_relative_path} decoded byte count {actual} != expected {expected}"
        ),
    })
}

fn missing_texture(role: PbrTextureRole, reason: &str) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.asset_scene.gltf.{}", role.field()),
        reason: reason.to_string(),
    }
}

fn texture_ref(texture: gltf::Texture<'_>, scene_source_relative_path: &str) -> GltfTextureRef {
    let image = texture.source();
    GltfTextureRef {
        texture_index: texture.index(),
        image_index: image.index(),
        source_relative_path: image_source_relative_path(scene_source_relative_path, &image),
    }
}

fn image_source_relative_path(scene_source_relative_path: &str, image: &gltf::Image<'_>) -> String {
    match image.source() {
        gltf::image::Source::Uri { uri, .. } => {
            if uri.starts_with("data:") {
                format!("{}#image[{}]", scene_source_relative_path, image.index())
            } else if let Some((parent, _)) = scene_source_relative_path.rsplit_once('/') {
                format!("{parent}/{uri}").replace('\\', "/")
            } else {
                uri.replace('\\', "/")
            }
        }
        gltf::image::Source::View { .. } => {
            format!("{}#image[{}]", scene_source_relative_path, image.index())
        }
    }
}
