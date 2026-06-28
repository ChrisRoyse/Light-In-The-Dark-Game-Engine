use std::path::Path;

use litd_engine::{
    EngineError,
    math::{Mat4, Vec3},
    render::editor_world::{EditorWorldSceneBuffers, EditorWorldVertex},
};

use crate::{
    asset_products::{AssetProduct, AssetProductKind, product_from_vault_record},
    asset_scene_texture::{
        BaseColorTextureRef, imported_base_color_texture, require_base_color_texture_ref,
    },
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
    let base_color_texture_ref =
        build
            .base_color_texture
            .clone()
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.asset_scene.gltf.base_color_texture".to_string(),
                reason: "scene has no primitive with a usable baseColorTexture".to_string(),
            })?;
    let base_color_texture = imported_base_color_texture(&base_color_texture_ref, &images)?;
    let base_color_texture_width = base_color_texture.width;
    let base_color_texture_height = base_color_texture.height;
    let base_color_texture_bytes = base_color_texture.rgba8.len();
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
        base_color_texture,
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
            base_color_texture_source_path: base_color_texture_ref.source_relative_path,
            base_color_texture_width,
            base_color_texture_height,
            base_color_texture_bytes,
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

#[derive(Default)]
struct SceneBuild {
    vertices: Vec<EditorWorldVertex>,
    indices: Vec<u32>,
    mesh_primitives: u32,
    base_color_texture: Option<BaseColorTextureRef>,
}

impl SceneBuild {
    fn record_base_color_texture(
        &mut self,
        texture_ref: BaseColorTextureRef,
    ) -> Result<(), EngineError> {
        if let Some(existing) = &self.base_color_texture {
            if existing != &texture_ref {
                return invalid_asset_scene(
                    "gltf.base_color_texture",
                    format!(
                        "single-pass editor world renderer found multiple baseColorTextures: {} and {}",
                        existing.source_relative_path, texture_ref.source_relative_path
                    ),
                );
            }
            return Ok(());
        }
        self.base_color_texture = Some(texture_ref);
        Ok(())
    }
}

fn append_node(
    node: gltf::Node<'_>,
    parent_transform: Mat4,
    buffers: &[gltf::buffer::Data],
    scene_source_relative_path: &str,
    build: &mut SceneBuild,
) -> Result<(), EngineError> {
    let transform = parent_transform * Mat4::from_cols_array_2d(&node.transform().matrix());
    if let Some(mesh) = node.mesh() {
        for primitive in mesh.primitives() {
            append_primitive(
                primitive,
                transform,
                buffers,
                scene_source_relative_path,
                build,
            )?;
        }
    }
    for child in node.children() {
        append_node(child, transform, buffers, scene_source_relative_path, build)?;
    }
    Ok(())
}

fn append_primitive(
    primitive: gltf::Primitive<'_>,
    transform: Mat4,
    buffers: &[gltf::buffer::Data],
    scene_source_relative_path: &str,
    build: &mut SceneBuild,
) -> Result<(), EngineError> {
    if primitive.mode() != gltf::mesh::Mode::Triangles {
        return invalid_asset_scene(
            "gltf.primitive.mode",
            format!("unsupported primitive mode {:?}", primitive.mode()),
        );
    }
    let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));
    let positions = reader
        .read_positions()
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.gltf.positions".to_string(),
            reason: "mesh primitive is missing POSITION data".to_string(),
        })?
        .collect::<Vec<_>>();
    if positions.is_empty() {
        return invalid_asset_scene("gltf.positions", "POSITION accessor is empty");
    }
    let uvs = reader
        .read_tex_coords(0)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.gltf.texcoord_0".to_string(),
            reason: "textured editor world mesh primitive is missing TEXCOORD_0".to_string(),
        })?
        .into_f32()
        .collect::<Vec<_>>();
    if uvs.len() != positions.len() {
        return invalid_asset_scene(
            "gltf.texcoord_0",
            "TEXCOORD_0 count must match POSITION count",
        );
    }
    let indices = reader
        .read_indices()
        .map(|read| read.into_u32().collect::<Vec<_>>())
        .unwrap_or_else(|| (0..positions.len() as u32).collect());
    let material_color = material_color(&primitive.material());
    let base_color_texture =
        require_base_color_texture_ref(&primitive.material(), scene_source_relative_path)?;
    build.record_base_color_texture(base_color_texture)?;
    if let Some(normals) = reader.read_normals().map(|read| read.collect::<Vec<_>>()) {
        append_with_normals(
            positions,
            normals,
            uvs,
            indices,
            transform,
            material_color,
            build,
        )?;
    } else {
        append_with_flat_normals(positions, uvs, indices, transform, material_color, build)?;
    }
    build.mesh_primitives += 1;
    Ok(())
}

fn append_with_normals(
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
    transform: Mat4,
    color: [f32; 4],
    build: &mut SceneBuild,
) -> Result<(), EngineError> {
    if normals.len() != positions.len() {
        return invalid_asset_scene("gltf.normals", "NORMAL count must match POSITION count");
    }
    let base = checked_vertex_base(build.vertices.len())?;
    for ((position, normal), uv) in positions.iter().zip(normals.iter()).zip(uvs.iter()) {
        build.vertices.push(vertex(
            transform_point(transform, *position)?,
            transform_normal(transform, *normal)?,
            *uv,
            color,
        ));
    }
    for index in indices {
        if index as usize >= normals.len() {
            return invalid_asset_scene(
                "gltf.indices",
                format!("index {index} exceeds vertex count"),
            );
        }
        build.indices.push(base + index);
    }
    Ok(())
}

fn append_with_flat_normals(
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
    transform: Mat4,
    color: [f32; 4],
    build: &mut SceneBuild,
) -> Result<(), EngineError> {
    if indices.len() % 3 != 0 {
        return invalid_asset_scene(
            "gltf.indices",
            "triangle primitive index count is not divisible by 3",
        );
    }
    for triangle in indices.chunks(3) {
        let points = [
            transform_point(transform, position_at(&positions, triangle[0])?.to_array())?,
            transform_point(transform, position_at(&positions, triangle[1])?.to_array())?,
            transform_point(transform, position_at(&positions, triangle[2])?.to_array())?,
        ];
        let texcoords = [
            uv_at(&uvs, triangle[0])?,
            uv_at(&uvs, triangle[1])?,
            uv_at(&uvs, triangle[2])?,
        ];
        let normal = (points[1] - points[0])
            .cross(points[2] - points[0])
            .normalize_or_zero();
        if normal == Vec3::ZERO {
            return invalid_asset_scene(
                "gltf.normals",
                "degenerate triangle cannot produce a normal",
            );
        }
        let base = checked_vertex_base(build.vertices.len())?;
        for (point, uv) in points.into_iter().zip(texcoords) {
            build.vertices.push(vertex(point, normal, uv, color));
        }
        build.indices.extend([base, base + 1, base + 2]);
    }
    Ok(())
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

fn transform_point(transform: Mat4, position: [f32; 3]) -> Result<Vec3, EngineError> {
    let point = transform.transform_point3(Vec3::from_array(position));
    if !point.is_finite() {
        return invalid_asset_scene("gltf.positions", "transformed POSITION is not finite");
    }
    Ok(point)
}

fn transform_normal(transform: Mat4, normal: [f32; 3]) -> Result<Vec3, EngineError> {
    let transformed = transform
        .transform_vector3(Vec3::from_array(normal))
        .normalize_or_zero();
    if !transformed.is_finite() || transformed == Vec3::ZERO {
        return invalid_asset_scene("gltf.normals", "transformed NORMAL is invalid");
    }
    Ok(transformed)
}

fn position_at(positions: &[[f32; 3]], index: u32) -> Result<Vec3, EngineError> {
    positions
        .get(index as usize)
        .copied()
        .map(Vec3::from_array)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.gltf.indices".to_string(),
            reason: format!("index {index} exceeds POSITION count"),
        })
}

fn uv_at(uvs: &[[f32; 2]], index: u32) -> Result<[f32; 2], EngineError> {
    uvs.get(index as usize)
        .copied()
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.gltf.indices".to_string(),
            reason: format!("index {index} exceeds TEXCOORD_0 count"),
        })
}

fn vertex(position: Vec3, normal: Vec3, uv: [f32; 2], color: [f32; 4]) -> EditorWorldVertex {
    EditorWorldVertex::new(position.to_array(), normal.to_array(), uv, color)
}

fn material_color(material: &gltf::Material<'_>) -> [f32; 4] {
    let base = material.pbr_metallic_roughness().base_color_factor();
    let emissive = material
        .emissive_factor()
        .into_iter()
        .fold(0.0_f32, f32::max);
    [base[0], base[1], base[2], emissive]
}

fn checked_vertex_base(len: usize) -> Result<u32, EngineError> {
    u32::try_from(len).map_err(|_| EngineError::UiRenderInvalidConfig {
        field: "editor.asset_scene.gltf.vertex_count".to_string(),
        reason: "scene exceeds u32 index space".to_string(),
    })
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
