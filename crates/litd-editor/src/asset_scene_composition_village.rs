use super::geometry::AssetPlacement;

pub(super) const MEDIEVAL_VILLAGE_ASSET_ID: &str = "medievalvillagemegakit";
pub(super) const MEDIEVAL_VILLAGE_GLTF_ROOT: &str = "extracted/quaternius/manual-game-kit/medievalvillagemegakit/Medieval_Village_MegaKit_Standard/Medieval_Village_MegaKit_Standard/glTF";

#[derive(Debug, Clone, Copy)]
pub(super) struct VillagePlacement {
    pub(super) file_name: &'static str,
    pub(super) translation: [f32; 3],
    pub(super) scale: f32,
    pub(super) yaw_degrees: f32,
    pub(super) map_kind: &'static str,
    pub(super) map_radius: f32,
    pub(super) color_tint: [f32; 4],
}

impl VillagePlacement {
    pub(super) fn asset_placement(self) -> AssetPlacement {
        AssetPlacement {
            file_name: self.file_name,
            translation: self.translation,
            scale: self.scale,
            yaw_degrees: self.yaw_degrees,
        }
    }
}

pub(super) fn village_placements() -> &'static [VillagePlacement] {
    &VILLAGE_PLACEMENTS
}

const VILLAGE_PLACEMENTS: [VillagePlacement; 22] = [
    tower(
        "Wall_UnevenBrick_Straight.gltf",
        -12.0,
        2.1,
        -18.0,
        4.2,
        -8.0,
        7.5,
    ),
    tower(
        "Wall_UnevenBrick_Window_Wide_Round.gltf",
        -12.0,
        14.2,
        -18.0,
        4.2,
        -8.0,
        7.5,
    ),
    tower(
        "Roof_Tower_RoundTiles.gltf",
        -12.0,
        25.6,
        -18.0,
        3.25,
        -8.0,
        8.5,
    ),
    tower(
        "Wall_UnevenBrick_Door_Round.gltf",
        17.0,
        1.8,
        -20.0,
        4.0,
        21.0,
        7.0,
    ),
    tower(
        "Wall_UnevenBrick_Straight.gltf",
        17.0,
        13.1,
        -20.0,
        4.0,
        21.0,
        7.0,
    ),
    tower(
        "Roof_Tower_RoundTiles.gltf",
        17.0,
        24.0,
        -20.0,
        3.0,
        21.0,
        8.0,
    ),
    wall(
        "Corner_ExteriorWide_Brick.gltf",
        -31.0,
        1.0,
        -10.0,
        5.4,
        17.0,
        6.0,
    ),
    wall("Wall_Arch.gltf", -22.0, 1.4, -6.0, 5.0, 35.0, 5.8),
    wall(
        "Wall_UnevenBrick_Straight.gltf",
        -4.0,
        1.7,
        -3.0,
        5.0,
        63.0,
        5.8,
    ),
    wall(
        "Wall_UnevenBrick_Window_Wide_Round.gltf",
        11.0,
        1.6,
        -4.0,
        5.0,
        75.0,
        5.8,
    ),
    wall(
        "DoorFrame_Round_Brick.gltf",
        29.0,
        1.0,
        -9.0,
        5.2,
        106.0,
        6.0,
    ),
    roof(
        "Roof_RoundTiles_8x14.gltf",
        -24.0,
        11.8,
        -6.0,
        3.4,
        35.0,
        7.0,
    ),
    roof("Roof_Front_Brick8.gltf", 5.0, 12.0, -2.0, 3.6, 65.0, 7.0),
    roof(
        "Roof_RoundTiles_8x14.gltf",
        27.0,
        11.6,
        -8.0,
        3.2,
        104.0,
        7.0,
    ),
    stair(
        "Stairs_Exterior_Platform.gltf",
        -8.0,
        1.1,
        -36.0,
        3.8,
        9.0,
        6.0,
    ),
    stair(
        "Stairs_Exterior_Straight.gltf",
        20.0,
        1.0,
        -36.0,
        3.8,
        -14.0,
        6.0,
    ),
    prop(
        "Prop_MetalFence_Ornament.gltf",
        -39.0,
        1.0,
        -2.0,
        4.2,
        83.0,
        4.0,
    ),
    prop(
        "Prop_MetalFence_Ornament.gltf",
        39.0,
        1.0,
        -4.0,
        4.2,
        -88.0,
        4.0,
    ),
    prop("Prop_Chimney2.gltf", -18.0, 20.0, -9.0, 3.5, 28.0, 3.0),
    prop("Prop_Chimney2.gltf", 19.0, 19.0, -11.0, 3.4, 101.0, 3.0),
    prop("Prop_Vine1.gltf", -28.0, 6.0, -6.0, 4.2, 26.0, 4.0),
    prop("Window_Roof_Wide.gltf", 3.0, 17.0, -6.0, 3.5, 66.0, 4.0),
];

const fn tower(
    file_name: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_radius: f32,
) -> VillagePlacement {
    placement(file_name, x, y, z, scale, yaw_degrees, "tower", map_radius)
}

const fn wall(
    file_name: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_radius: f32,
) -> VillagePlacement {
    placement(file_name, x, y, z, scale, yaw_degrees, "wall", map_radius)
}

const fn roof(
    file_name: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_radius: f32,
) -> VillagePlacement {
    placement(file_name, x, y, z, scale, yaw_degrees, "roof", map_radius)
}

const fn stair(
    file_name: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_radius: f32,
) -> VillagePlacement {
    placement(file_name, x, y, z, scale, yaw_degrees, "stair", map_radius)
}

const fn prop(
    file_name: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_radius: f32,
) -> VillagePlacement {
    placement(file_name, x, y, z, scale, yaw_degrees, "prop", map_radius)
}

const fn placement(
    file_name: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_kind: &'static str,
    map_radius: f32,
) -> VillagePlacement {
    VillagePlacement {
        file_name,
        translation: [x, y, z],
        scale,
        yaw_degrees,
        map_kind,
        map_radius,
        color_tint: tint_for_kind(map_kind),
    }
}

const fn tint_for_kind(map_kind: &'static str) -> [f32; 4] {
    match map_kind.as_bytes() {
        b"tower" => [0.28, 0.31, 0.37, 0.0],
        b"wall" => [0.26, 0.29, 0.35, 0.0],
        b"roof" => [0.035, 0.032, 0.040, 0.0],
        b"stair" => [0.24, 0.26, 0.30, 0.0],
        b"prop" => [0.24, 0.21, 0.17, 0.0],
        _ => [0.28, 0.29, 0.32, 0.0],
    }
}
