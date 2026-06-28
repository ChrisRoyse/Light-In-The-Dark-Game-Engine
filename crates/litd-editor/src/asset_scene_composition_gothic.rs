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
    arch(ruins!("Arch_Gothic.obj"), -8.0, 1.3, -24.0, 12.8, -8.0, 8.0),
    arch(
        ruins!("Arch_Gothic_RoundColumn.obj"),
        13.0,
        1.1,
        -25.0,
        11.8,
        18.0,
        8.0,
    ),
    arch(ruins!("Arch_Gothic.obj"), -29.0, 0.9, -4.0, 10.5, 42.0, 7.0),
    arch(
        ruins!("Arch_Gothic_RoundColumn.obj"),
        31.0,
        0.9,
        -6.0,
        10.5,
        -56.0,
        7.0,
    ),
    column(
        ruins!("Column_BridgeSupport.obj"),
        -43.0,
        -2.0,
        -25.0,
        16.0,
        0.0,
        7.0,
    ),
    column(
        ruins!("Column_BridgeSupport.obj"),
        43.0,
        -2.0,
        -24.0,
        15.5,
        0.0,
        7.0,
    ),
    column(
        ruins!("Column_Round_Short.obj"),
        -38.0,
        0.4,
        18.0,
        13.5,
        0.0,
        5.4,
    ),
    column(
        ruins!("Column_Round_Short.obj"),
        39.0,
        0.4,
        18.0,
        13.5,
        0.0,
        5.4,
    ),
    bridge(
        ruins!("BridgeSection.obj"),
        -4.0,
        -0.2,
        -42.0,
        9.2,
        0.0,
        9.0,
    ),
    bridge(
        ruins!("BridgeSection.obj"),
        17.0,
        -0.4,
        -42.0,
        8.2,
        6.0,
        8.0,
    ),
    candle(ruins!("Candles_1.obj"), -19.0, 1.1, -30.0, 8.2, -15.0, 3.2),
    candle(ruins!("Candles_2.obj"), 23.0, 1.1, -29.0, 8.2, 22.0, 3.2),
    tower(
        medieval!("PointyTower.obj"),
        -8.0,
        -1.4,
        -8.0,
        10.8,
        -14.0,
        9.0,
    ),
    tower(
        medieval!("LargeTower.obj"),
        9.0,
        -1.6,
        -10.0,
        10.2,
        18.0,
        9.0,
    ),
    tower(
        medieval!("LargeSquareTowerBricks.obj"),
        -22.0,
        -2.0,
        -15.0,
        8.8,
        28.0,
        8.0,
    ),
    tower(
        medieval!("LargeSimpleTower.obj"),
        25.0,
        -2.0,
        -14.0,
        9.0,
        -32.0,
        8.0,
    ),
    tower(
        medieval!("SmallSquareTowerBricks.obj"),
        -34.0,
        -1.0,
        11.0,
        7.4,
        58.0,
        6.0,
    ),
    tower(
        medieval!("SmallTower.obj"),
        36.0,
        -1.0,
        12.0,
        7.4,
        -58.0,
        6.0,
    ),
    wall(
        medieval!("TallWallBricks.obj"),
        -10.0,
        -0.6,
        9.0,
        8.2,
        90.0,
        7.0,
    ),
    wall(
        medieval!("TallWallEntrance.obj"),
        10.0,
        -0.6,
        9.0,
        8.2,
        90.0,
        7.0,
    ),
    wall(
        medieval!("WallEntranceBricks.obj"),
        -2.0,
        -0.4,
        26.0,
        8.6,
        0.0,
        7.0,
    ),
    wall(medieval!("WallBricks.obj"), 18.0, -0.4, 26.0, 8.2, 8.0, 6.0),
    wall(
        medieval!("WallBricks.obj"),
        -23.0,
        -0.4,
        24.0,
        8.2,
        -12.0,
        6.0,
    ),
    bridge(medieval!("Bridge.obj"), 0.0, -0.8, 40.0, 8.4, 0.0, 9.0),
    column(medieval!("Tower.obj"), -52.0, -4.0, -2.0, 6.8, 28.0, 5.0),
    column(medieval!("Tower.obj"), 52.0, -4.0, 0.0, 6.8, -28.0, 5.0),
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
        [0.42, 0.46, 0.52, 0.0],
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
        [0.36, 0.40, 0.46, 0.0],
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
        [0.38, 0.40, 0.43, 0.0],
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
        [0.30, 0.34, 0.40, 0.0],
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
        [0.28, 0.31, 0.36, 0.0],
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
