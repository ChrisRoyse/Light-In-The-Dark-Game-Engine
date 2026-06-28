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

const POLYHAVEN_PLACEMENTS: [PolyhavenPlacement; 5] = [
    placement(
        "sources/polyhaven/models/modular_fort_01/2k/modular_fort_01_2k.gltf",
        -18.0,
        0.4,
        -9.0,
        1.28,
        -10.0,
        "polyhaven_fort",
        42.0,
        [0.36, 0.42, 0.54, 0.0],
    ),
    placement(
        "sources/polyhaven/models/large_castle_door/2k/large_castle_door_2k.gltf",
        -5.0,
        1.4,
        -46.0,
        13.0,
        0.0,
        "polyhaven_gate",
        16.0,
        [0.42, 0.39, 0.34, 0.0],
    ),
    placement(
        "sources/polyhaven/models/coastal_cliff_01/2k/coastal_cliff_01_2k.gltf",
        -54.0,
        -18.0,
        10.0,
        0.62,
        88.0,
        "polyhaven_cliff",
        34.0,
        [0.30, 0.36, 0.46, 0.0],
    ),
    placement(
        "sources/polyhaven/models/rock_face_01/2k/rock_face_01_2k.gltf",
        63.0,
        -8.0,
        22.0,
        6.6,
        -36.0,
        "polyhaven_rock_face",
        18.0,
        [0.28, 0.34, 0.43, 0.0],
    ),
    placement(
        "sources/polyhaven/models/rock_face_01/2k/rock_face_01_2k.gltf",
        -64.0,
        -9.0,
        -39.0,
        5.8,
        38.0,
        "polyhaven_rock_face",
        16.0,
        [0.26, 0.32, 0.41, 0.0],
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
