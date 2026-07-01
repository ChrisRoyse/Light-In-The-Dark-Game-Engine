use super::geometry::AssetPlacement;

pub(super) const TOWER_DEFENSE_KIT_ASSET_ID: &str = "tower-defense-kit";
pub(super) const TOWER_DEFENSE_GLB_ROOT: &str =
    "extracted/kenney/game-kit/tower-defense-kit/Models/GLB_format";

#[derive(Debug, Clone, Copy)]
pub(super) struct KenneyPlacement {
    pub(super) file_name: &'static str,
    pub(super) translation: [f32; 3],
    pub(super) scale: f32,
    pub(super) yaw_degrees: f32,
    pub(super) map_kind: &'static str,
    pub(super) map_radius: f32,
    pub(super) color_tint: [f32; 4],
}

impl KenneyPlacement {
    pub(super) fn asset_placement(self) -> AssetPlacement {
        AssetPlacement {
            file_name: self.file_name,
            translation: self.translation,
            scale: self.scale,
            yaw_degrees: self.yaw_degrees,
        }
    }
}

pub(super) fn kenney_skyline_placements() -> &'static [KenneyPlacement] {
    &KENNEY_SKYLINE_PLACEMENTS
}

const KENNEY_SKYLINE_PLACEMENTS: [KenneyPlacement; 6] = [
    placement(
        "tower-square-middle-a.glb",
        -52.0,
        -4.0,
        -58.0,
        18.0,
        -12.0,
        "kenney_skyline_tower",
        15.0,
        STONE_TINT,
    ),
    placement(
        "tower-square-top-c.glb",
        -52.0,
        26.9,
        -58.0,
        18.2,
        -12.0,
        "kenney_skyline_roof",
        12.0,
        ROOF_TINT,
    ),
    placement(
        "tower-round-middle-a.glb",
        52.0,
        -4.5,
        -56.0,
        17.0,
        18.0,
        "kenney_skyline_tower",
        14.0,
        STONE_TINT,
    ),
    placement(
        "tower-square-roof-c.glb",
        52.0,
        25.9,
        -56.0,
        17.2,
        18.0,
        "kenney_skyline_roof",
        11.5,
        ROOF_TINT,
    ),
    placement(
        "wood-structure-high.glb",
        0.0,
        -3.5,
        -68.0,
        21.0,
        3.0,
        "kenney_skyline_watchpost",
        14.5,
        WOOD_TINT,
    ),
    placement(
        "detail-crystal-large.glb",
        0.0,
        17.5,
        -68.0,
        13.0,
        3.0,
        "kenney_skyline_crystal",
        12.0,
        CRYSTAL_TINT,
    ),
];

const STONE_TINT: [f32; 4] = [0.13, 0.16, 0.23, 0.0];
const ROOF_TINT: [f32; 4] = [0.09, 0.11, 0.17, 0.0];
const WOOD_TINT: [f32; 4] = [0.14, 0.12, 0.13, 0.0];
const CRYSTAL_TINT: [f32; 4] = [0.14, 0.46, 1.35, 1.5];

const fn placement(
    file_name: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_kind: &'static str,
    map_radius: f32,
    color_tint: [f32; 4],
) -> KenneyPlacement {
    KenneyPlacement {
        file_name,
        translation: [x, y, z],
        scale,
        yaw_degrees,
        map_kind,
        map_radius,
        color_tint,
    }
}
