use super::geometry::AssetPlacement;

#[derive(Debug, Clone, Copy)]
pub(super) struct PolyhavenPlacement {
    pub(super) relative_path: &'static str,
    pub(super) translation: [f32; 3],
    pub(super) scale: f32,
    pub(super) yaw_degrees: f32,
    pub(super) map_kind: &'static str,
    pub(super) map_radius: f32,
    pub(super) color_tint: [f32; 4],
}

impl PolyhavenPlacement {
    pub(super) fn asset_placement(self) -> AssetPlacement {
        AssetPlacement {
            file_name: self.relative_path,
            translation: self.translation,
            scale: self.scale,
            yaw_degrees: self.yaw_degrees,
        }
    }
}

pub(super) fn polyhaven_placements() -> &'static [PolyhavenPlacement] {
    &POLYHAVEN_PLACEMENTS
}

const POLYHAVEN_PLACEMENTS: [PolyhavenPlacement; 8] = [
    placement(
        "sources/polyhaven/models/modular_fort_01/2k/modular_fort_01_2k.gltf",
        -4.0,
        -1.2,
        -28.0,
        2.12,
        -4.0,
        "polyhaven_fort",
        50.0,
        [0.18, 0.23, 0.32, 0.0],
    ),
    placement(
        "sources/polyhaven/models/large_castle_door/2k/large_castle_door_2k.gltf",
        3.0,
        1.0,
        -49.0,
        20.5,
        0.0,
        "polyhaven_gate",
        19.0,
        [0.22, 0.24, 0.29, 0.0],
    ),
    placement(
        "sources/polyhaven/models/coastal_cliff_01/2k/coastal_cliff_01_2k.gltf",
        -58.0,
        -20.0,
        6.0,
        0.70,
        88.0,
        "polyhaven_cliff",
        34.0,
        [0.22, 0.28, 0.38, 0.0],
    ),
    placement(
        "sources/polyhaven/models/namaqualand_cliff_01/2k/namaqualand_cliff_01_2k.gltf",
        -42.0,
        -14.5,
        39.0,
        5.8,
        122.0,
        "polyhaven_foreground_cliff",
        24.0,
        [0.17, 0.22, 0.31, 0.0],
    ),
    placement(
        "sources/polyhaven/models/rock_face_01/2k/rock_face_01_2k.gltf",
        67.0,
        -10.0,
        30.0,
        7.4,
        -42.0,
        "polyhaven_rock_face",
        18.0,
        [0.20, 0.26, 0.35, 0.0],
    ),
    placement(
        "sources/polyhaven/models/rock_face_01/2k/rock_face_01_2k.gltf",
        -68.0,
        -10.5,
        -41.0,
        6.6,
        32.0,
        "polyhaven_rock_face",
        16.0,
        [0.19, 0.25, 0.34, 0.0],
    ),
    placement(
        "sources/polyhaven/models/rock_face_02/2k/rock_face_02_2k.gltf",
        37.0,
        -15.0,
        -58.0,
        7.2,
        -16.0,
        "polyhaven_rock_face",
        16.0,
        [0.18, 0.23, 0.32, 0.0],
    ),
    placement(
        "sources/polyhaven/models/stone_01/2k/stone_01_2k.gltf",
        0.0,
        -2.5,
        29.0,
        21.0,
        -6.0,
        "polyhaven_rock_face",
        19.0,
        [0.16, 0.20, 0.28, 0.0],
    ),
];

const fn placement(
    relative_path: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_kind: &'static str,
    map_radius: f32,
    color_tint: [f32; 4],
) -> PolyhavenPlacement {
    PolyhavenPlacement {
        relative_path,
        translation: [x, y, z],
        scale,
        yaw_degrees,
        map_kind,
        map_radius,
        color_tint,
    }
}
