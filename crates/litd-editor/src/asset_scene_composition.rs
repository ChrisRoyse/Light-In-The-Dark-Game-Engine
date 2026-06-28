use litd_engine::{
    EngineError,
    render::editor_world::{EditorWorldSceneBuffers, EditorWorldTextureData},
};

use crate::{
    asset_scene::{EditorAssetSceneReport, LoadedEditorAssetScene},
    asset_vault::{AssetVaultCatalog, AssetVaultRecord},
};

#[path = "asset_scene_composition_geometry.rs"]
mod geometry;
#[path = "asset_scene_composition_placements.rs"]
mod placements;
#[path = "asset_scene_composition_terrain.rs"]
mod terrain;
#[path = "asset_scene_composition_atlas.rs"]
mod texture_atlas;

use geometry::{CompositionBuild, CompositionStats, append_asset, bounds};
use placements::asset_placements;
use terrain::{add_island_terrain, add_path, add_selection_ring};
use texture_atlas::TextureAtlasBuilder;

const SCENE_NAME: &str = "vault_composition.stylized_nature_ed11_v1";
const SCENE_ID: &str = "litd.asset.composition.stylized_nature_ed11_v1";
const STYLIZED_ASSET_ID: &str = "stylizednaturemegakit";
const STYLIZED_ROOT: &str =
    "extracted/quaternius/manual-game-kit/stylizednaturemegakit/Stylized_Nature_MegaKit_Standard";
const STYLIZED_GLTF_ROOT: &str = "extracted/quaternius/manual-game-kit/stylizednaturemegakit/Stylized_Nature_MegaKit_Standard/glTF";
const PROCEDURAL_MATERIAL_COUNT: usize = 6;
const PROCEDURAL_TEXTURE_COUNT: usize = 3;

pub(super) fn load_composed_editor_world_asset_scene() -> Result<LoadedEditorAssetScene, EngineError>
{
    let catalog = AssetVaultCatalog::load_default_cached()?;
    let archive_record = stylized_archive_record(&catalog)?;
    let mut build = CompositionBuild::default();
    let mut stats = CompositionStats::default();
    let mut texture_atlas = TextureAtlasBuilder::new();

    add_island_terrain(&mut build)?;
    add_path(&mut build)?;
    add_selection_ring(&mut build)?;

    for placement in asset_placements() {
        let relative_path = format!("{STYLIZED_GLTF_ROOT}/{}", placement.file_name);
        let record = extracted_record(&catalog, &relative_path)?;
        let import = append_asset(record, *placement, &mut build, &mut texture_atlas)?;
        stats.source_paths.insert(record.relative_path.clone());
        stats.source_paths.extend(import.source_paths);
        stats.material_count += import.material_count;
        stats.texture_count += import.texture_count;
        stats.image_count += import.image_count;
    }

    let (bounds_min, bounds_max) = bounds(&build.vertices)?;
    let vertex_count = build.vertices.len();
    let index_count = build.indices.len();
    let mesh_primitives = build.mesh_primitives;
    let base_color = texture_atlas.into_texture_data()?;
    let normal = default_normal_texture()?;
    let metallic_roughness = default_metallic_roughness_texture()?;
    let base_color_texture_source_path = base_color.source_path.clone();
    let base_color_texture_width = base_color.width;
    let base_color_texture_height = base_color.height;
    let base_color_texture_bytes = base_color.rgba8.len();
    let normal_texture_bytes = normal.rgba8.len();
    let metallic_roughness_texture_bytes = metallic_roughness.rgba8.len();

    let scene = EditorWorldSceneBuffers::new(
        SCENE_NAME,
        SCENE_ID,
        STYLIZED_ROOT,
        stats.source_paths.len() as u32,
        (stats.material_count + PROCEDURAL_MATERIAL_COUNT) as u32,
        (stats.texture_count + PROCEDURAL_TEXTURE_COUNT) as u32,
        stats.image_count as u32,
        build.vertices,
        build.indices,
        mesh_primitives,
        base_color,
        normal,
        metallic_roughness,
    )?;

    Ok(LoadedEditorAssetScene {
        report: EditorAssetSceneReport {
            product_id: SCENE_ID.to_string(),
            source_relative_path: STYLIZED_ROOT.to_string(),
            source_sha256: archive_record.sha256.clone(),
            dependency_count: stats.source_paths.len(),
            material_count: stats.material_count + PROCEDURAL_MATERIAL_COUNT,
            texture_count: stats.texture_count + PROCEDURAL_TEXTURE_COUNT,
            image_count: stats.image_count,
            base_color_texture_source_path,
            base_color_texture_width,
            base_color_texture_height,
            base_color_texture_bytes,
            normal_texture_source_path: "generated://gltf-spec-default/normal-flat".to_string(),
            normal_texture_width: 1,
            normal_texture_height: 1,
            normal_texture_bytes,
            metallic_roughness_texture_source_path:
                "generated://gltf-spec-default/metallic-roughness".to_string(),
            metallic_roughness_texture_width: 1,
            metallic_roughness_texture_height: 1,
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

fn stylized_archive_record(catalog: &AssetVaultCatalog) -> Result<&AssetVaultRecord, EngineError> {
    catalog
        .records()
        .iter()
        .find(|record| record.record_type == "download" && record.asset_id == STYLIZED_ASSET_ID)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.composition.archive_record".to_string(),
            reason: format!("missing source archive manifest row for {STYLIZED_ASSET_ID}"),
        })
}

fn extracted_record<'a>(
    catalog: &'a AssetVaultCatalog,
    relative_path: &str,
) -> Result<&'a AssetVaultRecord, EngineError> {
    let record = catalog
        .records()
        .iter()
        .find(|record| record.record_type == "extraction" && record.relative_path == relative_path)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.composition.record".to_string(),
            reason: format!("missing extracted vault record {relative_path}"),
        })?;
    if !record.absolute_path.is_file() {
        return invalid_composition(
            "record.exists",
            format!(
                "extracted vault file is missing: {}",
                record.absolute_path.display()
            ),
        );
    }
    Ok(record)
}

fn default_normal_texture() -> Result<EditorWorldTextureData, EngineError> {
    EditorWorldTextureData::new(
        "composition-default-normal",
        "generated://gltf-spec-default/normal-flat",
        1,
        1,
        vec![128, 128, 255, 255],
    )
}

fn default_metallic_roughness_texture() -> Result<EditorWorldTextureData, EngineError> {
    EditorWorldTextureData::new(
        "composition-default-metallic-roughness",
        "generated://gltf-spec-default/metallic-roughness",
        1,
        1,
        vec![255, 255, 0, 255],
    )
}

fn invalid_composition<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(EngineError::UiRenderInvalidConfig {
        field: format!("editor.asset_scene.composition.{}", field.into()),
        reason: reason.into(),
    })
}
