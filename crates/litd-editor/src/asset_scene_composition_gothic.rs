use super::geometry::AssetPlacement;

#[derive(Debug, Clone, Copy)]
pub(super) struct GothicPlacement {
    pub(super) relative_path: &'static str,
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
            file_name: self.relative_path,
            translation: self.translation,
            scale: self.scale,
            yaw_degrees: self.yaw_degrees,
        }
    }

    pub(super) fn mtl_relative_path(self) -> String {
        self.relative_path.replace(".obj", ".mtl")
    }
}

pub(super) fn gothic_placements() -> &'static [GothicPlacement] {
    &GOTHIC_PLACEMENTS
}

macro_rules! ruins {
    ($file:literal) => {
        concat!(
            "sources/quaternius/game-kit/ultimatemodularruins/OBJ/",
            $file
        )
    };
}

macro_rules! medieval {
    ($file:literal) => {
        concat!(
            "sources/quaternius/game-kit/modularmedievalbuildings/OBJ/",
            $file
        )
    };
}

const GOTHIC_PLACEMENTS: [GothicPlacement; 26] = [
    arch(
        ruins!("Arch_Gothic.obj"),
        -10.0,
        1.0,
        -31.0,
        13.6,
        -8.0,
        9.0,
    ),
    arch(
        ruins!("Arch_Gothic_RoundColumn.obj"),
        13.0,
        1.1,
        -31.0,
        13.2,
        18.0,
        9.0,
    ),
    arch(
        ruins!("Arch_Gothic.obj"),
        -32.0,
        0.7,
        -12.0,
        11.0,
        42.0,
        7.5,
    ),
    arch(
        ruins!("Arch_Gothic_RoundColumn.obj"),
        33.0,
        0.8,
        -13.0,
        11.0,
        -56.0,
        7.5,
    ),
    column(
        ruins!("Column_BridgeSupport.obj"),
        -39.0,
        -2.4,
        -32.0,
        16.2,
        0.0,
        7.5,
    ),
    column(
        ruins!("Column_BridgeSupport.obj"),
        40.0,
        -2.4,
        -31.0,
        16.0,
        0.0,
        7.5,
    ),
    column(
        ruins!("Column_Round_Short.obj"),
        -43.0,
        0.4,
        10.0,
        13.0,
        0.0,
        5.8,
    ),
    column(
        ruins!("Column_Round_Short.obj"),
        43.0,
        0.4,
        10.0,
        13.0,
        0.0,
        5.8,
    ),
    bridge(
        ruins!("BridgeSection.obj"),
        -4.0,
        -0.2,
        -49.0,
        10.2,
        0.0,
        9.5,
    ),
    bridge(
        ruins!("BridgeSection.obj"),
        17.0,
        -0.4,
        -48.0,
        9.6,
        6.0,
        8.8,
    ),
    candle(ruins!("Candles_1.obj"), -17.0, 1.2, -35.0, 10.2, -15.0, 3.8),
    candle(ruins!("Candles_2.obj"), 21.0, 1.2, -34.0, 10.2, 22.0, 3.8),
    tower(
        medieval!("PointyTower.obj"),
        -11.0,
        -2.5,
        -20.0,
        11.2,
        -14.0,
        9.0,
    ),
    tower(
        medieval!("LargeTower.obj"),
        8.0,
        -2.7,
        -20.0,
        11.0,
        18.0,
        9.0,
    ),
    tower(
        medieval!("LargeSquareTowerBricks.obj"),
        -27.0,
        -2.9,
        -23.0,
        9.4,
        28.0,
        8.0,
    ),
    tower(
        medieval!("LargeSimpleTower.obj"),
        27.0,
        -2.9,
        -22.0,
        9.4,
        -32.0,
        8.0,
    ),
    tower(
        medieval!("SmallSquareTowerBricks.obj"),
        -37.0,
        -1.0,
        3.0,
        7.0,
        58.0,
        6.0,
    ),
    tower(
        medieval!("SmallTower.obj"),
        38.0,
        -1.0,
        2.0,
        7.0,
        -58.0,
        6.0,
    ),
    wall(
        medieval!("TallWallBricks.obj"),
        -12.0,
        -0.8,
        2.0,
        8.6,
        90.0,
        7.0,
    ),
    wall(
        medieval!("TallWallEntrance.obj"),
        10.0,
        -0.8,
        2.0,
        8.6,
        90.0,
        7.0,
    ),
    wall(
        medieval!("WallEntranceBricks.obj"),
        -2.0,
        -0.4,
        19.0,
        8.4,
        0.0,
        7.0,
    ),
    wall(medieval!("WallBricks.obj"), 19.0, -0.4, 18.0, 8.2, 8.0, 6.2),
    wall(
        medieval!("WallBricks.obj"),
        -24.0,
        -0.4,
        17.0,
        8.2,
        -12.0,
        6.2,
    ),
    bridge(medieval!("Bridge.obj"), 0.0, -0.8, 32.0, 8.8, 0.0, 8.8),
    column(medieval!("Tower.obj"), -55.0, -4.0, -8.0, 6.4, 28.0, 5.0),
    column(medieval!("Tower.obj"), 55.0, -4.0, -7.0, 6.4, -28.0, 5.0),
];

const fn arch(
    relative_path: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_radius: f32,
) -> GothicPlacement {
    placement(
        relative_path,
        x,
        y,
        z,
        scale,
        yaw_degrees,
        "gothic_arch",
        map_radius,
        [0.13, 0.17, 0.24, 0.0],
    )
}

const fn column(
    relative_path: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_radius: f32,
) -> GothicPlacement {
    placement(
        relative_path,
        x,
        y,
        z,
        scale,
        yaw_degrees,
        "gothic_column",
        map_radius,
        [0.12, 0.15, 0.22, 0.0],
    )
}

const fn bridge(
    relative_path: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_radius: f32,
) -> GothicPlacement {
    placement(
        relative_path,
        x,
        y,
        z,
        scale,
        yaw_degrees,
        "gothic_bridge",
        map_radius,
        [0.12, 0.14, 0.20, 0.0],
    )
}

const fn candle(
    relative_path: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_radius: f32,
) -> GothicPlacement {
    placement(
        relative_path,
        x,
        y,
        z,
        scale,
        yaw_degrees,
        "gothic_fire",
        map_radius,
        [1.45, 0.66, 0.30, 2.85],
    )
}

const fn tower(
    relative_path: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_radius: f32,
) -> GothicPlacement {
    placement(
        relative_path,
        x,
        y,
        z,
        scale,
        yaw_degrees,
        "gothic_tower",
        map_radius,
        [0.09, 0.11, 0.16, 0.0],
    )
}

const fn wall(
    relative_path: &'static str,
    x: f32,
    y: f32,
    z: f32,
    scale: f32,
    yaw_degrees: f32,
    map_radius: f32,
) -> GothicPlacement {
    placement(
        relative_path,
        x,
        y,
        z,
        scale,
        yaw_degrees,
        "gothic_wall",
        map_radius,
        [0.09, 0.11, 0.16, 0.0],
    )
}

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
) -> GothicPlacement {
    GothicPlacement {
        relative_path,
        translation: [x, y, z],
        scale,
        yaw_degrees,
        map_kind,
        map_radius,
        color_tint,
    }
}
