use super::geometry::AssetPlacement;

pub(super) const ULTIMATE_MODULAR_RUINS_OBJ_ROOT: &str =
    "sources/quaternius/game-kit/ultimatemodularruins/OBJ";

#[derive(Debug, Clone, Copy)]
pub(super) struct GothicPlacement {
    pub(super) file_name: &'static str,
    pub(super) translation: [f32; 3],
    pub(super) scale: f32,
    pub(super) yaw_degrees: f32,
    pub(super) map_kind: &'static str,
    pub(super) map_radius: f32,
    pub(super) color_tint: [f32; 4],
}

impl GothicPlacement {
    pub(super) fn asset_placement(self) -> AssetPlacement {
        AssetPlacement {
            file_name: self.file_name,
            translation: self.translation,
            scale: self.scale,
            yaw_degrees: self.yaw_degrees,
        }
    }

    pub(super) fn mtl_file_name(self) -> String {
        self.file_name.replace(".obj", ".mtl")
    }
}

pub(super) fn gothic_placements() -> &'static [GothicPlacement] {
    &GOTHIC_PLACEMENTS
}

const GOTHIC_PLACEMENTS: [GothicPlacement; 12] = [
    arch("Arch_Gothic.obj", -8.0, 1.3, -24.0, 12.8, -8.0, 8.0),
    arch(
        "Arch_Gothic_RoundColumn.obj",
        13.0,
        1.1,
        -25.0,
        11.8,
        18.0,
        8.0,
    ),
    arch("Arch_Gothic.obj", -29.0, 0.9, -4.0, 10.5, 42.0, 7.0),
    arch(
        "Arch_Gothic_RoundColumn.obj",
        31.0,
        0.9,
        -6.0,
        10.5,
        -56.0,
        7.0,
    ),
    column(
        "Column_BridgeSupport.obj",
        -43.0,
        -2.0,
        -25.0,
        16.0,
        0.0,
        7.0,
    ),
    column(
        "Column_BridgeSupport.obj",
        43.0,
        -2.0,
        -24.0,
        15.5,
        0.0,
        7.0,
    ),
    column("Column_Round_Short.obj", -38.0, 0.4, 18.0, 13.5, 0.0, 5.4),
    column("Column_Round_Short.obj", 39.0, 0.4, 18.0, 13.5, 0.0, 5.4),
    bridge("BridgeSection.obj", -4.0, -0.2, -42.0, 9.2, 0.0, 9.0),
    bridge("BridgeSection.obj", 17.0, -0.4, -42.0, 8.2, 6.0, 8.0),
    candle("Candles_1.obj", -19.0, 1.1, -30.0, 8.2, -15.0, 3.2),
    candle("Candles_2.obj", 23.0, 1.1, -29.0, 8.2, 22.0, 3.2),
];

const fn arch(
    file_name: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_radius: f32,
) -> GothicPlacement {
    placement(
        file_name,
        x,
        y,
        z,
        scale,
        yaw_degrees,
        "gothic_arch",
        map_radius,
        [0.42, 0.46, 0.52, 0.0],
    )
}

const fn column(
    file_name: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_radius: f32,
) -> GothicPlacement {
    placement(
        file_name,
        x,
        y,
        z,
        scale,
        yaw_degrees,
        "gothic_column",
        map_radius,
        [0.36, 0.40, 0.46, 0.0],
    )
}

const fn bridge(
    file_name: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_radius: f32,
) -> GothicPlacement {
    placement(
        file_name,
        x,
        y,
        z,
        scale,
        yaw_degrees,
        "gothic_bridge",
        map_radius,
        [0.38, 0.40, 0.43, 0.0],
    )
}

const fn candle(
    file_name: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_radius: f32,
) -> GothicPlacement {
    placement(
        file_name,
        x,
        y,
        z,
        scale,
        yaw_degrees,
        "gothic_fire",
        map_radius,
        [1.25, 0.58, 0.28, 1.85],
    )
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
    color_tint: [f32; 4],
) -> GothicPlacement {
    GothicPlacement {
        file_name,
        translation: [x, y, z],
        scale,
        yaw_degrees,
        map_kind,
        map_radius,
        color_tint,
    }
}
