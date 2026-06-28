use super::geometry::AssetPlacement;

pub(super) fn asset_placements() -> &'static [AssetPlacement] {
    &ASSET_PLACEMENTS
}

const ASSET_PLACEMENTS: [AssetPlacement; 26] = [
    placement("CommonTree_1.gltf", -42.0, 0.0, -31.0, 2.2, 18.0),
    placement("CommonTree_2.gltf", -28.0, 0.0, -35.0, 2.1, -22.0),
    placement("CommonTree_4.gltf", -45.0, 0.0, -6.0, 2.4, 64.0),
    placement("CommonTree_5.gltf", 42.0, 0.0, 21.0, 2.2, 144.0),
    placement("Pine_1.gltf", 32.0, 0.0, -29.0, 2.4, 8.0),
    placement("Pine_3.gltf", 48.0, 0.0, -10.0, 2.2, -44.0),
    placement("Pine_5.gltf", 24.0, 0.0, 31.0, 2.4, 94.0),
    placement("CommonTree_3.gltf", -15.0, 0.0, 28.0, 2.0, -72.0),
    placement("Pine_4.gltf", 6.0, 0.0, 35.0, 2.0, 35.0),
    placement("DeadTree_3.gltf", -54.0, 0.0, 19.0, 5.4, 12.0),
    placement("Rock_Medium_1.gltf", -3.0, 0.0, -3.0, 3.2, -15.0),
    placement("Rock_Medium_2.gltf", 16.0, 0.0, -16.0, 2.8, 32.0),
    placement("Rock_Medium_3.gltf", -30.0, 0.0, 14.0, 3.0, 78.0),
    placement("Bush_Common_Flowers.gltf", -18.0, 0.0, -24.0, 3.4, 28.0),
    placement("Bush_Common_Flowers.gltf", 20.0, 0.0, 12.0, 3.2, -36.0),
    placement("Fern_1.gltf", -4.0, 0.0, 18.0, 3.0, 114.0),
    placement("Plant_1_Big.gltf", 31.0, 0.0, 3.0, 3.0, 40.0),
    placement("Plant_7_Big.gltf", -37.0, 0.0, -20.0, 3.1, -18.0),
    placement("Grass_Common_Tall.gltf", 2.0, 0.0, -23.0, 4.0, 8.0),
    placement("Grass_Wispy_Tall.gltf", 29.0, 0.0, -2.0, 3.8, 76.0),
    placement("Flower_3_Group.gltf", -9.0, 0.0, 7.0, 2.8, 0.0),
    placement("Flower_4_Group.gltf", 12.0, 0.0, 24.0, 2.7, 88.0),
    placement("Mushroom_Common.gltf", -23.0, 0.0, 5.0, 2.5, 30.0),
    placement("Mushroom_Laetiporus.gltf", 36.0, 0.0, -20.0, 2.4, -48.0),
    placement("RockPath_Round_Wide.gltf", -9.0, 0.05, -14.0, 4.2, -18.0),
    placement("RockPath_Square_Wide.gltf", 16.0, 0.05, 4.0, 4.1, 24.0),
];

const fn placement(
    file_name: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
) -> AssetPlacement {
    AssetPlacement {
        file_name,
        translation: [x, y, z],
        scale,
        yaw_degrees,
    }
}
