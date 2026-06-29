use super::*;

use crate::{
    asset_products::{AssetProduct, product_from_vault_record},
    asset_vault::AssetVaultCatalog,
};

#[test]
fn loads_real_polyhaven_gltf_as_editor_world_scene() {
    let product = real_product(DEFAULT_EDITOR_WORLD_GLTF);
    let loaded = load_editor_world_asset_scene(&product).unwrap();
    let report = loaded.report;

    assert_eq!(report.product_id, product.product_id);
    assert_eq!(report.source_relative_path, DEFAULT_EDITOR_WORLD_GLTF);
    assert_eq!(report.dependency_count, 4);
    assert_eq!(report.material_count, 1);
    assert_eq!(report.texture_count, 3);
    assert_eq!(report.image_count, 3);
    assert_eq!(
        report.base_color_texture_source_path,
        "sources/polyhaven/models/mountainside/2k/textures/mountainside_diff_2k.jpg"
    );
    assert_eq!(report.base_color_texture_width, 2048);
    assert_eq!(report.base_color_texture_height, 2048);
    assert_eq!(report.base_color_texture_bytes, 16_777_216);
    assert_eq!(
        report.normal_texture_source_path,
        "sources/polyhaven/models/mountainside/2k/textures/mountainside_nor_gl_2k.jpg"
    );
    assert_eq!(report.normal_texture_width, 2048);
    assert_eq!(report.normal_texture_height, 2048);
    assert_eq!(report.normal_texture_bytes, 16_777_216);
    assert_eq!(
        report.metallic_roughness_texture_source_path,
        "sources/polyhaven/models/mountainside/2k/textures/mountainside_arm_2k.jpg"
    );
    assert_eq!(report.metallic_roughness_texture_width, 2048);
    assert_eq!(report.metallic_roughness_texture_height, 2048);
    assert_eq!(report.metallic_roughness_texture_bytes, 16_777_216);
    assert_eq!(report.vertex_count, 80_238);
    assert_eq!(report.index_count, 460_416);
    assert_eq!(report.triangle_count, 153_472);
    assert_eq!(report.mesh_primitives, 1);
    assert!((report.fitted_bounds_min[1] - 0.0).abs() < 0.001);
    assert!(longest_extent(&report) <= 96.001);
    assert_eq!(report.world_map.source_kind, "gltf_fitted_bounds");
    assert_eq!(report.world_map.outline.len(), 4);
    assert_eq!(report.world_map.feature_count(), 4);
    println!(
        "asset_scene_happy product={} source={} base_color={} base_color_dims={}x{} base_color_bytes={} normal={} normal_dims={}x{} normal_bytes={} metallic_roughness={} metallic_roughness_dims={}x{} metallic_roughness_bytes={} vertices={} indices={} materials={} textures={} images={} bounds_min={:?} bounds_max={:?}",
        report.product_id,
        report.source_relative_path,
        report.base_color_texture_source_path,
        report.base_color_texture_width,
        report.base_color_texture_height,
        report.base_color_texture_bytes,
        report.normal_texture_source_path,
        report.normal_texture_width,
        report.normal_texture_height,
        report.normal_texture_bytes,
        report.metallic_roughness_texture_source_path,
        report.metallic_roughness_texture_width,
        report.metallic_roughness_texture_height,
        report.metallic_roughness_texture_bytes,
        report.vertex_count,
        report.index_count,
        report.material_count,
        report.texture_count,
        report.image_count,
        report.fitted_bounds_min,
        report.fitted_bounds_max
    );
}

#[test]
fn default_editor_world_uses_real_stylized_nature_composition() {
    let loaded = load_default_editor_world_asset_scene().unwrap();
    let report = loaded.report;

    assert_eq!(
        report.product_id,
        "litd.asset.composition.stylized_nature_ed11_v1"
    );
    assert_eq!(
        report.source_relative_path,
        "extracted/quaternius/manual-game-kit/stylizednaturemegakit/Stylized_Nature_MegaKit_Standard"
    );
    assert_eq!(
        report.source_sha256,
        "298f6732b872e4cf7b30e6e7abf9641c7f6dc6b326df37ac089533ed7e3d58c9"
    );
    assert!(report.dependency_count >= 70);
    assert!(report.material_count >= 40);
    assert!(report.texture_count >= 35);
    assert!(report.image_count >= 30);
    assert!(
        report.base_color_texture_source_path.starts_with(
            "generated://texture-atlas/stylized-nature-base-color?tile_size=512&tiles="
        )
    );
    assert_eq!(report.base_color_texture_bytes, 67_108_864);
    let normal_source = &report.normal_texture_source_path;
    assert!(
        normal_source
            .starts_with("generated://texture-atlas/stylized-nature-normal?tile_size=512&tiles=")
    );
    assert!(normal_source.contains("&gltf_normal_tiles="));
    assert!(!normal_source.contains("&gltf_normal_tiles=0&"));
    assert!(normal_source.contains("&manifest_normal_tiles=4"));
    assert_eq!(report.normal_texture_bytes, 67_108_864);
    let mr_source = &report.metallic_roughness_texture_source_path;
    assert!(mr_source.starts_with(
        "generated://texture-atlas/stylized-nature-metallic-roughness?tile_size=512&tiles="
    ));
    assert!(mr_source.contains("&gltf_metallic_roughness_tiles="));
    assert!(!mr_source.contains("&gltf_metallic_roughness_tiles=0&"));
    assert!(mr_source.contains("&manifest_metallic_roughness_tiles=4"));
    assert_eq!(report.metallic_roughness_texture_bytes, 67_108_864);
    assert!(report.vertex_count > 10_000);
    assert_eq!(report.index_count % 3, 0);
    assert!(report.triangle_count > 75_000);
    assert!(
        report.triangle_count <= 1_048_576,
        "default editor world composition must stay inside the live renderer budget, got {} triangles",
        report.triangle_count
    );
    assert!(
        report.triangle_count >= 1_005_000,
        "foreground Polyhaven cliff, KayKit grave gate dressing, ruin depth clusters, and Kenney skyline towers should be present in the real scene, got {} triangles",
        report.triangle_count
    );
    assert!(report.mesh_primitives >= 75);
    assert!(report.fitted_bounds_min[0] <= -88.0);
    assert!(report.fitted_bounds_max[0] >= 88.0);
    assert!(report.fitted_bounds_min[1] <= -22.0);
    assert!(report.fitted_bounds_max[1] >= 45.0);
    assert!(report.fitted_bounds_min[2] <= -66.0);
    assert!(report.fitted_bounds_max[2] >= 60.0);
    assert_eq!(
        report.world_map.source_kind,
        "composition.stylized_nature_ed11_v1"
    );
    assert_eq!(report.world_map.outline.len(), 64);
    assert_eq!(report.world_map.areas.len(), 20);
    assert_eq!(report.world_map.points.len(), 194);
    assert_eq!(report.world_map.rings.len(), 2);
    assert!(
        report
            .world_map
            .rings
            .iter()
            .any(|ring| ring.kind == "selection"
                && ring.center_xz[1] >= 30.0
                && ring.radius >= 9.0),
        "ED11 world view needs a visible foreground selection ring; rings={:?}",
        report.world_map.rings
    );
    assert!(report.world_map.feature_count() >= 280);
    assert!(
        report
            .world_map
            .areas
            .iter()
            .any(|area| area.kind == "polyhaven_ruins_surface")
    );
    assert!(
        report
            .world_map
            .areas
            .iter()
            .any(|area| area.kind == "polyhaven_rocky_surface")
    );
    assert!(
        report
            .world_map
            .areas
            .iter()
            .any(|area| area.kind == "polyhaven_mossy_surface")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "crystal")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "fire")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "bones")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "spire")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "gothic_arch")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "gothic_fire")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "gothic_tower")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "gothic_wall")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "polyhaven_fort")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "polyhaven_cliff")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "polyhaven_foreground_cliff")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "ruin_skyline_tower")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "ruin_skyline_wall")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "ruin_skyline_banner")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "graveyard_anchor")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "graveyard_fence")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "graveyard_fire")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "dead_tree")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "kaykit_gate")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "kaykit_grave")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "kaykit_lantern")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "kaykit_pillar")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "kenney_skyline_tower")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "kenney_skyline_roof")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "kenney_skyline_crystal")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "kenney_skyline_watchpost")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "warm_light_pool")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "cool_light_pool")
    );
    assert!(
        report
            .world_map
            .points
            .iter()
            .any(|point| point.kind == "atmospheric_fog_veil")
    );
    println!(
        "asset_scene_default_composition source={} sha={} dependencies={} materials={} textures={} images={} vertices={} indices={} triangles={} primitives={} bounds_min={:?} bounds_max={:?} map_kind={} map_features={}",
        report.source_relative_path,
        report.source_sha256,
        report.dependency_count,
        report.material_count,
        report.texture_count,
        report.image_count,
        report.vertex_count,
        report.index_count,
        report.triangle_count,
        report.mesh_primitives,
        report.fitted_bounds_min,
        report.fitted_bounds_max,
        report.world_map.source_kind,
        report.world_map.feature_count()
    );
}

#[test]
fn blank_editor_world_scene_has_zero_authored_geometry_and_valid_map() {
    let loaded = load_blank_editor_world_asset_scene().unwrap();
    let report = loaded.report;

    assert_eq!(report.product_id, "litd.editor.blank_world.authoring_v1");
    assert_eq!(
        report.source_relative_path,
        "generated://editor/blank-world/authoring-v1"
    );
    assert_eq!(report.dependency_count, 0);
    assert_eq!(report.material_count, 0);
    assert_eq!(report.texture_count, 0);
    assert_eq!(report.image_count, 0);
    assert_eq!(report.vertex_count, 0);
    assert_eq!(report.index_count, 0);
    assert_eq!(report.triangle_count, 0);
    assert_eq!(report.mesh_primitives, 0);
    assert_eq!(report.world_map.source_kind, "blank_authoring_bounds");
    assert_eq!(report.world_map.outline.len(), 4);
    assert_eq!(report.world_map.feature_count(), 4);
    println!(
        "blank_scene product={} source={} vertices={} indices={} triangles={} primitives={} bounds_min={:?} bounds_max={:?} map_kind={} map_features={}",
        report.product_id,
        report.source_relative_path,
        report.vertex_count,
        report.index_count,
        report.triangle_count,
        report.mesh_primitives,
        report.fitted_bounds_min,
        report.fitted_bounds_max,
        report.world_map.source_kind,
        report.world_map.feature_count()
    );
}

#[test]
fn flat_color_gltf_mesh_fails_loud_without_base_color_texture() {
    let product =
        real_product("sources/quaternius/game-kit/animatedmech/Flat_Colors/glTF/Stan.gltf");
    println!(
        "edge=flat_color_gltf before_product={} before_source={} expected_pbr_texture_set=required",
        product.product_id, product.source_relative_path
    );

    let error = scene_error(&product);

    assert!(
        error.contains("editor.asset_scene.gltf.base_color_texture")
            || error.contains("editor.asset_scene.gltf.normal_texture")
            || error.contains("editor.asset_scene.gltf.metallic_roughness_texture")
    );
    println!(
        "edge=flat_color_gltf after_product={} error={}",
        product.product_id, error
    );
}

#[test]
fn fbx_mesh_product_fails_loud_for_world_scene_loader() {
    let product = real_product("sources/quaternius/game-kit/medievaldungeon/FBX/Rock1.fbx");
    println!(
        "edge=fbx_scene before_product={} before_source={}",
        product.product_id, product.source_relative_path
    );

    let error = scene_error(&product);

    assert!(error.contains("editor.asset_scene.source.extension"));
    println!(
        "edge=fbx_scene after_product={} error={}",
        product.product_id, error
    );
}

#[test]
fn texture_product_fails_loud_for_world_scene_loader() {
    let product = real_product(
        "sources/kaykit/game-kit/KayKit-Dungeon-Remastered-1.0/addons/kaykit_dungeon_remastered/Assets/texture/dungeon_texture.png",
    );
    println!(
        "edge=texture_scene before_product={} before_kind={:?}",
        product.product_id, product.product_kind
    );

    let error = scene_error(&product);

    assert!(error.contains("editor.asset_scene.product.kind"));
    println!(
        "edge=texture_scene after_product={} error={}",
        product.product_id, error
    );
}

#[test]
fn missing_recorded_dependency_fails_loud_before_import() {
    let mut product = real_product(DEFAULT_EDITOR_WORLD_GLTF);
    let before_dependency_count = product.dependencies.len();
    product.dependencies[0] =
        "sources/polyhaven/models/mountainside/2k/missing-mountainside.bin".to_string();
    println!(
        "edge=missing_scene_dependency before_product={} before_dependency_count={}",
        product.product_id, before_dependency_count
    );

    let error = scene_error(&product);

    assert!(error.contains("editor.asset_product.dependencies.exists"));
    println!(
        "edge=missing_scene_dependency after_product={} after_dependency_count={} error={}",
        product.product_id,
        product.dependencies.len(),
        error
    );
}

fn real_product(relative_path: &str) -> AssetProduct {
    let record = AssetVaultCatalog::load_default()
        .unwrap()
        .records()
        .iter()
        .find(|record| record.relative_path == relative_path)
        .cloned()
        .unwrap_or_else(|| panic!("missing real vault record {relative_path}"));
    product_from_vault_record(&record).unwrap()
}

fn scene_error(product: &AssetProduct) -> String {
    match load_editor_world_asset_scene(product) {
        Ok(_) => panic!("expected editor asset scene load to fail"),
        Err(error) => error.to_string(),
    }
}

fn longest_extent(report: &EditorAssetSceneReport) -> f32 {
    let size = [
        report.fitted_bounds_max[0] - report.fitted_bounds_min[0],
        report.fitted_bounds_max[1] - report.fitted_bounds_min[1],
        report.fitted_bounds_max[2] - report.fitted_bounds_min[2],
    ];
    size.into_iter().fold(0.0_f32, f32::max)
}
