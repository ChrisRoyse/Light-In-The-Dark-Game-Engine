use std::path::Path;

use litd_engine::{
    EngineError,
    math::{Mat4, Vec3},
    render::editor_world::{EditorWorldSceneBuffers, EditorWorldVertex},
};

use crate::{
    asset_products::{AssetProduct, AssetProductKind, product_from_vault_record},
    asset_scene_geometry::{SceneBuild, append_node},
    asset_scene_texture::imported_pbr_textures,
    asset_vault::AssetVaultCatalog,
    gltf_validation::validate_gltf_source,
};

pub const DEFAULT_EDITOR_WORLD_GLTF: &str =
    "sources/polyhaven/models/mountainside/2k/mountainside_2k.gltf";
const WORLD_TARGET_EXTENT: f32 = 96.0;

pub struct LoadedEditorAssetScene {
    pub scene: EditorWorldSceneBuffers,
    pub report: EditorAssetSceneReport,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditorAssetSceneReport {
    pub product_id: String,
    pub source_relative_path: String,
    pub source_sha256: String,
    pub dependency_count: usize,
    pub material_count: usize,
    pub texture_count: usize,
    pub image_count: usize,
    pub base_color_texture_source_path: String,
    pub base_color_texture_width: u32,
    pub base_color_texture_height: u32,
    pub base_color_texture_bytes: usize,
    pub normal_texture_source_path: String,
    pub normal_texture_width: u32,
    pub normal_texture_height: u32,
    pub normal_texture_bytes: usize,
    pub metallic_roughness_texture_source_path: String,
    pub metallic_roughness_texture_width: u32,
    pub metallic_roughness_texture_height: u32,
    pub metallic_roughness_texture_bytes: usize,
    pub vertex_count: usize,
    pub index_count: usize,
    pub triangle_count: usize,
    pub mesh_primitives: u32,
    pub fitted_bounds_min: [f32; 3],
    pub fitted_bounds_max: [f32; 3],
}

pub fn load_default_editor_world_asset_scene() -> Result<LoadedEditorAssetScene, EngineError> {
    let catalog = AssetVaultCatalog::load_default_cached()?;
    let record = catalog
        .records()
        .iter()
        .find(|record| record.relative_path == DEFAULT_EDITOR_WORLD_GLTF)
        .cloned()
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.default_record".to_string(),
            reason: format!("missing default editor world glTF record {DEFAULT_EDITOR_WORLD_GLTF}"),
        })?;
    let product = product_from_vault_record(&record)?;
    load_editor_world_asset_scene(&product)
}

pub fn load_editor_world_asset_scene(
    product: &AssetProduct,
) -> Result<LoadedEditorAssetScene, EngineError> {
    product.validate()?;
    if product.product_kind != AssetProductKind::Mesh {
        return invalid_asset_scene("product.kind", "editor world scene requires a mesh product");
    }
    let extension = Path::new(&product.source_relative_path)
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase());
    if !matches!(extension.as_deref(), Some("gltf" | "glb")) {
        return invalid_asset_scene(
            "source.extension",
            "editor world scene loader currently accepts only glTF/GLB products",
        );
    }
    let source_path = Path::new(&product.source_absolute_path);
    let validation = validate_gltf_source(source_path, &product.source_relative_path)?;
    let (document, buffers, images) =
        gltf::import(source_path).map_err(|error| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.gltf.import".to_string(),
            reason: format!(
                "{} failed glTF scene import: {error}",
                source_path.display()
            ),
        })?;

    let mut build = SceneBuild::default();
    let scene = document
        .default_scene()
        .or_else(|| document.scenes().next())
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.gltf.scene".to_string(),
            reason: "glTF product has no scene to render".to_string(),
        })?;
    for node in scene.nodes() {
        append_node(
            node,
            Mat4::IDENTITY,
            &buffers,
            product.source_relative_path.as_str(),
            &mut build,
        )?;
    }
    let pbr_texture_refs =
        build
            .pbr_textures
            .clone()
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.asset_scene.gltf.pbr_textures".to_string(),
                reason: "scene has no primitive with a complete PBR texture set".to_string(),
            })?;
    let pbr_textures = imported_pbr_textures(&pbr_texture_refs, &images)?;
    let base_color_texture_width = pbr_textures.base_color.width;
    let base_color_texture_height = pbr_textures.base_color.height;
    let base_color_texture_bytes = pbr_textures.base_color.rgba8.len();
    let normal_texture_width = pbr_textures.normal.width;
    let normal_texture_height = pbr_textures.normal.height;
    let normal_texture_bytes = pbr_textures.normal.rgba8.len();
    let metallic_roughness_texture_width = pbr_textures.metallic_roughness.width;
    let metallic_roughness_texture_height = pbr_textures.metallic_roughness.height;
    let metallic_roughness_texture_bytes = pbr_textures.metallic_roughness.rgba8.len();
    let (bounds_min, bounds_max) = fit_to_editor_world(&mut build.vertices)?;
    let vertex_count = build.vertices.len();
    let index_count = build.indices.len();
    let mesh_primitives = build.mesh_primitives;
    if validation.index_count != index_count || validation.primitive_count as u32 != mesh_primitives
    {
        return invalid_asset_scene(
            "gltf.buffer_counts",
            "validated glTF counts do not match extracted render buffers",
        );
    }
    let material_count = document.materials().count();
    let texture_count = document.textures().count();
    let image_count = images.len();
    let scene = EditorWorldSceneBuffers::new(
        format!("gltf_asset.{}", clean_scene_segment(&product.title)),
        product.product_id.clone(),
        product.source_relative_path.clone(),
        product.dependencies.len() as u32,
        material_count as u32,
        texture_count as u32,
        image_count as u32,
        build.vertices,
        build.indices,
        build.mesh_primitives,
        pbr_textures.base_color,
        pbr_textures.normal,
        pbr_textures.metallic_roughness,
    )?;
    Ok(LoadedEditorAssetScene {
        report: EditorAssetSceneReport {
            product_id: product.product_id.clone(),
            source_relative_path: product.source_relative_path.clone(),
            source_sha256: product.source_sha256.clone(),
            dependency_count: product.dependencies.len(),
            material_count,
            texture_count,
            image_count,
            base_color_texture_source_path: pbr_texture_refs.base_color.source_relative_path,
            base_color_texture_width,
            base_color_texture_height,
            base_color_texture_bytes,
            normal_texture_source_path: pbr_texture_refs.normal.source_relative_path,
            normal_texture_width,
            normal_texture_height,
            normal_texture_bytes,
            metallic_roughness_texture_source_path: pbr_texture_refs
                .metallic_roughness
                .source_relative_path,
            metallic_roughness_texture_width,
            metallic_roughness_texture_height,
            metallic_roughness_texture_bytes,
            vertex_count,
            index_count,
            triangle_count: index_count / 3,
            mesh_primitives,
            fitted_bounds_min: bounds_min.to_array(),
            fitted_bounds_max: bounds_max.to_array(),
        },
        scene,
    })
}

fn fit_to_editor_world(vertices: &mut [EditorWorldVertex]) -> Result<(Vec3, Vec3), EngineError> {
    let (min, max) = bounds(vertices)?;
    let size = max - min;
    let longest = size.x.max(size.y).max(size.z);
    if !longest.is_finite() || longest <= 0.0 {
        return invalid_asset_scene(
            "gltf.bounds",
            "mesh bounds must have non-zero finite extent",
        );
    }
    let scale = WORLD_TARGET_EXTENT / longest;
    let origin = Vec3::new((min.x + max.x) * 0.5, min.y, (min.z + max.z) * 0.5);
    for vertex in &mut *vertices {
        let fitted = (Vec3::from_array(vertex.position) - origin) * scale;
        vertex.position = fitted.to_array();
    }
    bounds(vertices)
}

fn bounds(vertices: &[EditorWorldVertex]) -> Result<(Vec3, Vec3), EngineError> {
    let Some(first) = vertices.first() else {
        return invalid_asset_scene("gltf.geometry", "scene has no renderable vertices");
    };
    let mut min = Vec3::from_array(first.position);
    let mut max = min;
    for vertex in vertices {
        let point = Vec3::from_array(vertex.position);
        if !point.is_finite() {
            return invalid_asset_scene("gltf.positions", "POSITION contains non-finite values");
        }
        min = min.min(point);
        max = max.max(point);
    }
    Ok((min, max))
}

fn clean_scene_segment(value: &str) -> String {
    value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

fn invalid_asset_scene<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(EngineError::UiRenderInvalidConfig {
        field: format!("editor.asset_scene.{}", field.into()),
        reason: reason.into(),
    })
}

#[cfg(test)]
#[path = "asset_scene_tests.rs"]
mod tests;
