use litd_engine::{EngineError, render::editor_world::EditorWorldTextureData};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BaseColorTextureRef {
    pub texture_index: usize,
    pub image_index: usize,
    pub source_relative_path: String,
}

pub(super) fn require_base_color_texture_ref(
    material: &gltf::Material<'_>,
    scene_source_relative_path: &str,
) -> Result<BaseColorTextureRef, EngineError> {
    let info = material
        .pbr_metallic_roughness()
        .base_color_texture()
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.gltf.base_color_texture".to_string(),
            reason: "mesh primitive material is missing a PBR baseColorTexture".to_string(),
        })?;
    let texture = info.texture();
    let image = texture.source();
    Ok(BaseColorTextureRef {
        texture_index: texture.index(),
        image_index: image.index(),
        source_relative_path: image_source_relative_path(scene_source_relative_path, &image),
    })
}

pub(super) fn imported_base_color_texture(
    texture_ref: &BaseColorTextureRef,
    images: &[gltf::image::Data],
) -> Result<EditorWorldTextureData, EngineError> {
    let image =
        images
            .get(texture_ref.image_index)
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.asset_scene.gltf.base_color_texture.image".to_string(),
                reason: format!(
                    "baseColorTexture references missing imported image {}",
                    texture_ref.image_index
                ),
            })?;
    let rgba8 = rgba8_pixels(image, &texture_ref.source_relative_path)?;
    EditorWorldTextureData::new(
        "gltf_base_color",
        texture_ref.source_relative_path.clone(),
        image.width,
        image.height,
        rgba8,
    )
    .map_err(|error| EngineError::UiRenderInvalidConfig {
        field: "editor.asset_scene.gltf.base_color_texture".to_string(),
        reason: error.to_string(),
    })
}

fn rgba8_pixels(
    image: &gltf::image::Data,
    source_relative_path: &str,
) -> Result<Vec<u8>, EngineError> {
    let pixel_count = (image.width as usize)
        .checked_mul(image.height as usize)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.gltf.base_color_texture.size".to_string(),
            reason: format!("{source_relative_path} dimensions overflow pixel count"),
        })?;
    match image.format {
        gltf::image::Format::R8G8B8A8 => {
            let expected =
                pixel_count
                    .checked_mul(4)
                    .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                        field: "editor.asset_scene.gltf.base_color_texture.size".to_string(),
                        reason: format!(
                            "{source_relative_path} dimensions overflow rgba8 byte count"
                        ),
                    })?;
            if image.pixels.len() != expected {
                return invalid_texture_bytes(source_relative_path, image.pixels.len(), expected);
            }
            Ok(image.pixels.clone())
        }
        gltf::image::Format::R8G8B8 => {
            let expected =
                pixel_count
                    .checked_mul(3)
                    .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                        field: "editor.asset_scene.gltf.base_color_texture.size".to_string(),
                        reason: format!(
                            "{source_relative_path} dimensions overflow rgb8 byte count"
                        ),
                    })?;
            if image.pixels.len() != expected {
                return invalid_texture_bytes(source_relative_path, image.pixels.len(), expected);
            }
            let mut rgba8 = Vec::with_capacity(pixel_count * 4);
            for rgb in image.pixels.chunks_exact(3) {
                rgba8.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
            Ok(rgba8)
        }
        format => Err(EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.gltf.base_color_texture.format".to_string(),
            reason: format!("{source_relative_path} uses unsupported base-color format {format:?}"),
        }),
    }
}

fn invalid_texture_bytes<T>(
    source_relative_path: &str,
    actual: usize,
    expected: usize,
) -> Result<T, EngineError> {
    Err(EngineError::UiRenderInvalidConfig {
        field: "editor.asset_scene.gltf.base_color_texture.bytes".to_string(),
        reason: format!(
            "{source_relative_path} decoded byte count {actual} != expected {expected}"
        ),
    })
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
