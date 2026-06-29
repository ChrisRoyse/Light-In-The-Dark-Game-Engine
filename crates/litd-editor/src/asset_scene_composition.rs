use litd_engine::{EngineError, render::editor_world::EditorWorldSceneBuffers};
use tracing::warn;

use crate::{
    asset_scene::{
        EditorAssetSceneReport, EditorWorldMapArea, EditorWorldMapPoint, EditorWorldMapReport,
        EditorWorldMapRing, LoadedEditorAssetScene,
    },
    asset_vault::AssetVaultCatalog,
};

#[path = "asset_scene_composition_architecture.rs"]
mod architecture;
#[path = "asset_scene_composition_citadel.rs"]
mod citadel;
#[path = "asset_scene_composition_citadel_detail.rs"]
mod citadel_detail;
#[path = "asset_scene_composition_depth_clusters.rs"]
mod depth_clusters;
#[path = "asset_scene_composition_dressing.rs"]
mod dressing;
#[path = "asset_scene_composition_geometry.rs"]
mod geometry;
#[path = "asset_scene_composition_gothic.rs"]
mod gothic;
#[path = "asset_scene_composition_kenney.rs"]
mod kenney;
#[path = "asset_scene_composition_light_layers.rs"]
mod light_layers;
#[path = "asset_scene_composition_obj.rs"]
mod obj;
#[path = "asset_scene_composition_placements.rs"]
mod placements;
#[path = "asset_scene_composition_polyhaven.rs"]
mod polyhaven;
#[path = "asset_scene_composition_silhouette.rs"]
mod silhouette;
#[path = "asset_scene_composition_sources.rs"]
mod sources;
#[path = "asset_scene_composition_surface_layers.rs"]
mod surface_layers;
#[path = "asset_scene_composition_terrain.rs"]
mod terrain;
#[path = "asset_scene_composition_atlas.rs"]
mod texture_atlas;
#[path = "asset_scene_composition_vfx.rs"]
mod vfx;
#[path = "asset_scene_composition_village.rs"]
mod village;

use architecture::{CASTLE_KIT_ASSET_ID, CASTLE_KIT_GLB_ROOT, architecture_placements};
use citadel::{MODULAR_DUNGEON_GLB_ROOT, MODULAR_DUNGEON_KIT_ASSET_ID, citadel_placements};
use citadel_detail::add_citadel_gothic_detail;
use depth_clusters::depth_cluster_placements;
use dressing::dressing_placements;
use geometry::{CompositionBuild, CompositionStats, append_asset_tinted, bounds};
use gothic::gothic_placements;
use kenney::{TOWER_DEFENSE_GLB_ROOT, TOWER_DEFENSE_KIT_ASSET_ID, kenney_skyline_placements};
use light_layers::{add_atmospheric_light_layers, light_layer_map_points};
use obj::append_obj_asset_tinted;
use placements::asset_placements;
use polyhaven::polyhaven_placements;
use silhouette::add_floating_cliff_silhouette;
use sources::{extracted_record, invalid_composition, manifest_file_record, source_archive_record};
use surface_layers::{add_surface_decal_layers, surface_decal_map_areas};
use terrain::{
    PATH_SURFACES, RIFT_SURFACES, SELECTION_RINGS, add_island_terrain, add_path,
    add_selection_ring, island_outline_xz,
};
use texture_atlas::TextureAtlasBuilder;
use vfx::{add_rift_beacon_layers, rift_beacon_map_points};
use village::{MEDIEVAL_VILLAGE_ASSET_ID, MEDIEVAL_VILLAGE_GLTF_ROOT, village_placements};

const SCENE_NAME: &str = "vault_composition.stylized_nature_ed11_v1";
const SCENE_ID: &str = "litd.asset.composition.stylized_nature_ed11_v1";
const STYLIZED_ASSET_ID: &str = "stylizednaturemegakit";
const STYLIZED_ROOT: &str =
    "extracted/quaternius/manual-game-kit/stylizednaturemegakit/Stylized_Nature_MegaKit_Standard";
const STYLIZED_GLTF_ROOT: &str = "extracted/quaternius/manual-game-kit/stylizednaturemegakit/Stylized_Nature_MegaKit_Standard/glTF";
const PROCEDURAL_MATERIAL_COUNT: usize = 16;
const PROCEDURAL_TEXTURE_COUNT: usize = 3;

pub(super) fn load_composed_editor_world_asset_scene() -> Result<LoadedEditorAssetScene, EngineError>
{
    let catalog = AssetVaultCatalog::load_default_cached()?;
    let archive_record = source_archive_record(&catalog, STYLIZED_ASSET_ID)?;
    let castle_archive_record = source_archive_record(&catalog, CASTLE_KIT_ASSET_ID)?;
    let dungeon_archive_record = source_archive_record(&catalog, MODULAR_DUNGEON_KIT_ASSET_ID)?;
    let village_archive_record = source_archive_record(&catalog, MEDIEVAL_VILLAGE_ASSET_ID)?;
    let tower_defense_archive_record = source_archive_record(&catalog, TOWER_DEFENSE_KIT_ASSET_ID)?;
    let mut build = CompositionBuild::default();
    let mut stats = CompositionStats::default();
    let mut texture_atlas = TextureAtlasBuilder::new();

    stats
        .source_paths
        .insert(archive_record.relative_path.clone());
    stats
        .source_paths
        .insert(castle_archive_record.relative_path.clone());
    stats
        .source_paths
        .insert(dungeon_archive_record.relative_path.clone());
    stats
        .source_paths
        .insert(village_archive_record.relative_path.clone());
    stats
        .source_paths
        .insert(tower_defense_archive_record.relative_path.clone());

    add_island_terrain(&mut build)?;
    add_floating_cliff_silhouette(&mut build)?;
    add_citadel_gothic_detail(&mut build)?;
    add_atmospheric_light_layers(&mut build)?;
    add_rift_beacon_layers(&mut build)?;
    add_path(&mut build)?;
    add_selection_ring(&mut build)?;
    let surface_stats = add_surface_decal_layers(&catalog, &mut build, &mut texture_atlas)?;
    stats.source_paths.extend(surface_stats.source_paths);
    stats.material_count += surface_stats.material_count;
    stats.texture_count += surface_stats.texture_count;
    stats.image_count += surface_stats.image_count;

    for placement in asset_placements() {
        let relative_path = format!("{STYLIZED_GLTF_ROOT}/{}", placement.file_name);
        let record = extracted_record(&catalog, &relative_path)?;
        let import = append_asset_tinted(
            record,
            *placement,
            stylized_asset_tint(placement.file_name),
            &mut build,
            &mut texture_atlas,
        )?;
        stats.source_paths.insert(record.relative_path.clone());
        stats.source_paths.extend(import.source_paths);
        stats.material_count += import.material_count;
        stats.texture_count += import.texture_count;
        stats.image_count += import.image_count;
        stats.degenerate_triangle_count += import.degenerate_triangle_count;
    }

    for placement in architecture_placements() {
        let relative_path = format!("{CASTLE_KIT_GLB_ROOT}/{}", placement.file_name);
        let record = extracted_record(&catalog, &relative_path)?;
        let import = append_asset_tinted(
            record,
            placement.asset_placement(),
            [0.34, 0.38, 0.46, 0.0],
            &mut build,
            &mut texture_atlas,
        )?;
        stats.source_paths.insert(record.relative_path.clone());
        stats.source_paths.extend(import.source_paths);
        stats.material_count += import.material_count;
        stats.texture_count += import.texture_count;
        stats.image_count += import.image_count;
        stats.degenerate_triangle_count += import.degenerate_triangle_count;
    }

    for placement in citadel_placements() {
        let relative_path = format!("{MODULAR_DUNGEON_GLB_ROOT}/{}", placement.file_name);
        let record = extracted_record(&catalog, &relative_path)?;
        let import = append_asset_tinted(
            record,
            placement.asset_placement(),
            [0.30, 0.33, 0.40, 0.0],
            &mut build,
            &mut texture_atlas,
        )?;
        stats.source_paths.insert(record.relative_path.clone());
        stats.source_paths.extend(import.source_paths);
        stats.material_count += import.material_count;
        stats.texture_count += import.texture_count;
        stats.image_count += import.image_count;
        stats.degenerate_triangle_count += import.degenerate_triangle_count;
    }

    for placement in village_placements() {
        let relative_path = format!("{MEDIEVAL_VILLAGE_GLTF_ROOT}/{}", placement.file_name);
        let record = extracted_record(&catalog, &relative_path)?;
        let import = append_asset_tinted(
            record,
            placement.asset_placement(),
            placement.color_tint,
            &mut build,
            &mut texture_atlas,
        )?;
        stats.source_paths.insert(record.relative_path.clone());
        stats.source_paths.extend(import.source_paths);
        stats.material_count += import.material_count;
        stats.texture_count += import.texture_count;
        stats.image_count += import.image_count;
        stats.degenerate_triangle_count += import.degenerate_triangle_count;
    }

    for placement in kenney_skyline_placements() {
        let relative_path = format!("{TOWER_DEFENSE_GLB_ROOT}/{}", placement.file_name);
        let record = manifest_file_record(&catalog, &relative_path)?;
        let import = append_asset_tinted(
            record,
            placement.asset_placement(),
            placement.color_tint,
            &mut build,
            &mut texture_atlas,
        )?;
        stats.source_paths.insert(record.relative_path.clone());
        stats.source_paths.extend(import.source_paths);
        stats.material_count += import.material_count;
        stats.texture_count += import.texture_count;
        stats.image_count += import.image_count;
        stats.degenerate_triangle_count += import.degenerate_triangle_count;
    }

    for placement in gothic_placements() {
        let mtl_relative_path = placement.mtl_relative_path();
        let record = manifest_file_record(&catalog, placement.relative_path)?;
        let mtl_record = manifest_file_record(&catalog, &mtl_relative_path)?;
        let import = append_obj_asset_tinted(
            record,
            mtl_record,
            placement.asset_placement(),
            placement.color_tint,
            &mut build,
        )?;
        stats.source_paths.insert(record.relative_path.clone());
        stats.source_paths.insert(mtl_record.relative_path.clone());
        stats.source_paths.extend(import.source_paths);
        stats.material_count += import.material_count;
        stats.texture_count += import.texture_count;
        stats.image_count += import.image_count;
        stats.degenerate_triangle_count += import.degenerate_triangle_count;
    }

    for placement in polyhaven_placements() {
        let record = manifest_file_record(&catalog, placement.relative_path)?;
        let import = append_asset_tinted(
            record,
            placement.asset_placement(),
            placement.color_tint,
            &mut build,
            &mut texture_atlas,
        )?;
        stats.source_paths.insert(record.relative_path.clone());
        stats.source_paths.extend(import.source_paths);
        stats.material_count += import.material_count;
        stats.texture_count += import.texture_count;
        stats.image_count += import.image_count;
        stats.degenerate_triangle_count += import.degenerate_triangle_count;
    }

    for placement in depth_cluster_placements() {
        let record = manifest_file_record(&catalog, placement.relative_path)?;
        let import = append_asset_tinted(
            record,
            placement.asset_placement(),
            placement.color_tint,
            &mut build,
            &mut texture_atlas,
        )?;
        stats.source_paths.insert(record.relative_path.clone());
        stats.source_paths.extend(import.source_paths);
        stats.material_count += import.material_count;
        stats.texture_count += import.texture_count;
        stats.image_count += import.image_count;
        stats.degenerate_triangle_count += import.degenerate_triangle_count;
    }

    for placement in dressing_placements() {
        let record = manifest_file_record(&catalog, placement.relative_path)?;
        let import = append_asset_tinted(
            record,
            placement.asset_placement(),
            placement.color_tint,
            &mut build,
            &mut texture_atlas,
        )?;
        stats.source_paths.insert(record.relative_path.clone());
        stats.source_paths.extend(import.source_paths);
        stats.material_count += import.material_count;
        stats.texture_count += import.texture_count;
        stats.image_count += import.image_count;
        stats.degenerate_triangle_count += import.degenerate_triangle_count;
    }

    if stats.degenerate_triangle_count > 0 {
        warn!(
            scene_id = SCENE_ID,
            culled_degenerate_triangle_count = stats.degenerate_triangle_count,
            "culled degenerate triangles from editor composition scene"
        );
    }

    let (bounds_min, bounds_max) = bounds(&build.vertices)?;
    let vertex_count = build.vertices.len();
    let index_count = build.indices.len();
    let mesh_primitives = build.mesh_primitives;
    let atlas_textures = texture_atlas.into_texture_data()?;
    let base_color = atlas_textures.base_color;
    let normal = atlas_textures.normal;
    let metallic_roughness = atlas_textures.metallic_roughness;
    let base_color_texture_source_path = base_color.source_path.clone();
    let base_color_texture_width = base_color.width;
    let base_color_texture_height = base_color.height;
    let base_color_texture_bytes = base_color.rgba8.len();
    let normal_texture_source_path = normal.source_path.clone();
    let normal_texture_width = normal.width;
    let normal_texture_height = normal.height;
    let normal_texture_bytes = normal.rgba8.len();
    let metallic_roughness_texture_source_path = metallic_roughness.source_path.clone();
    let metallic_roughness_texture_width = metallic_roughness.width;
    let metallic_roughness_texture_height = metallic_roughness.height;
    let metallic_roughness_texture_bytes = metallic_roughness.rgba8.len();
    let world_map = composition_map_report(bounds_min.to_array(), bounds_max.to_array())?;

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
            normal_texture_source_path,
            normal_texture_width,
            normal_texture_height,
            normal_texture_bytes,
            metallic_roughness_texture_source_path,
            metallic_roughness_texture_width,
            metallic_roughness_texture_height,
            metallic_roughness_texture_bytes,
            vertex_count,
            index_count,
            triangle_count: index_count / 3,
            mesh_primitives,
            fitted_bounds_min: bounds_min.to_array(),
            fitted_bounds_max: bounds_max.to_array(),
            world_map,
        },
        scene,
    })
}

fn composition_map_report(
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
) -> Result<EditorWorldMapReport, EngineError> {
    let mut areas = Vec::with_capacity(PATH_SURFACES.len() + RIFT_SURFACES.len());
    areas.extend(PATH_SURFACES.into_iter().map(|surface| EditorWorldMapArea {
        kind: "path".to_string(),
        points: surface.points_xz(),
    }));
    areas.extend(
        RIFT_SURFACES
            .into_iter()
            .enumerate()
            .map(|(index, rift)| EditorWorldMapArea {
                kind: if index == 0 {
                    "rift_blue".to_string()
                } else {
                    "rift_lava".to_string()
                },
                points: rift.surface.points_xz(),
            }),
    );
    areas.extend(surface_decal_map_areas());

    let mut points = asset_placements()
        .iter()
        .map(|placement| EditorWorldMapPoint {
            kind: placement_map_kind(placement.file_name).to_string(),
            world_xz: [placement.translation[0], placement.translation[2]],
            radius: placement.scale,
        })
        .collect::<Vec<_>>();
    points.extend(
        architecture_placements()
            .iter()
            .map(|placement| EditorWorldMapPoint {
                kind: placement.map_kind.to_string(),
                world_xz: [placement.translation[0], placement.translation[2]],
                radius: placement.map_radius,
            }),
    );
    points.extend(
        citadel_placements()
            .iter()
            .map(|placement| EditorWorldMapPoint {
                kind: placement.map_kind.to_string(),
                world_xz: [placement.translation[0], placement.translation[2]],
                radius: placement.map_radius,
            }),
    );
    points.extend(
        village_placements()
            .iter()
            .map(|placement| EditorWorldMapPoint {
                kind: placement.map_kind.to_string(),
                world_xz: [placement.translation[0], placement.translation[2]],
                radius: placement.map_radius,
            }),
    );
    points.extend(
        kenney_skyline_placements()
            .iter()
            .map(|placement| EditorWorldMapPoint {
                kind: placement.map_kind.to_string(),
                world_xz: [placement.translation[0], placement.translation[2]],
                radius: placement.map_radius,
            }),
    );
    points.extend(
        gothic_placements()
            .iter()
            .map(|placement| EditorWorldMapPoint {
                kind: placement.map_kind.to_string(),
                world_xz: [placement.translation[0], placement.translation[2]],
                radius: placement.map_radius,
            }),
    );
    points.extend(
        polyhaven_placements()
            .iter()
            .map(|placement| EditorWorldMapPoint {
                kind: placement.map_kind.to_string(),
                world_xz: [placement.translation[0], placement.translation[2]],
                radius: placement.map_radius,
            }),
    );
    points.extend(
        depth_cluster_placements()
            .iter()
            .map(|placement| EditorWorldMapPoint {
                kind: placement.map_kind.to_string(),
                world_xz: [placement.translation[0], placement.translation[2]],
                radius: placement.map_radius,
            }),
    );
    points.extend(
        dressing_placements()
            .iter()
            .map(|placement| EditorWorldMapPoint {
                kind: placement.map_kind.to_string(),
                world_xz: [placement.translation[0], placement.translation[2]],
                radius: placement.map_radius,
            }),
    );
    points.extend(light_layer_map_points());
    points.extend(rift_beacon_map_points());
    let rings = SELECTION_RINGS
        .into_iter()
        .map(|ring| EditorWorldMapRing {
            kind: "selection".to_string(),
            center_xz: ring.center_xz,
            radius: ring.outer_radius,
        })
        .collect::<Vec<_>>();

    EditorWorldMapReport::new(
        "composition.stylized_nature_ed11_v1",
        [bounds_min[0], bounds_min[2]],
        [bounds_max[0], bounds_max[2]],
        island_outline_xz(64)?,
        areas,
        points,
        rings,
    )
}

fn placement_map_kind(file_name: &str) -> &'static str {
    let lower = file_name.to_ascii_lowercase();
    if lower.contains("tree") || lower.contains("pine") {
        "tree"
    } else if lower.contains("rock") {
        "rock"
    } else if lower.contains("mushroom") {
        "mushroom"
    } else if lower.contains("flower") || lower.contains("plant") || lower.contains("grass") {
        "plant"
    } else {
        "doodad"
    }
}

fn stylized_asset_tint(file_name: &str) -> [f32; 4] {
    let lower = file_name.to_ascii_lowercase();
    if lower.contains("tree") || lower.contains("pine") {
        [0.09, 0.13, 0.11, 0.0]
    } else if lower.contains("rock") || lower.contains("pebble") {
        [0.30, 0.36, 0.44, 0.0]
    } else if lower.contains("mushroom") {
        [0.32, 0.38, 0.58, 0.90]
    } else if lower.contains("flower") || lower.contains("plant") || lower.contains("grass") {
        [0.16, 0.21, 0.17, 0.0]
    } else {
        [0.30, 0.34, 0.36, 0.0]
    }
}
