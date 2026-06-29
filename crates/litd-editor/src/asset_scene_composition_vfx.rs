use litd_engine::{
    EngineError,
    math::{Vec2, Vec3},
    render::editor_world::EditorWorldVertex,
};

use crate::asset_scene::EditorWorldMapPoint;

use super::{geometry::CompositionBuild, invalid_composition, terrain::terrain_height_at};

const WHITE_ATLAS_UV: [f32; 2] = [0.015, 0.015];

#[derive(Debug, Clone, Copy)]
struct RiftBeacon {
    kind: &'static str,
    base_xz: [f32; 2],
    yaw_degrees: f32,
    width: f32,
    height: f32,
    color: [f32; 4],
}

const RIFT_BEACONS: [RiftBeacon; 6] = [
    blue_beacon([-68.0, -24.0], -32.0, 2.0, 34.0),
    lava_beacon([70.0, 28.0], 38.0, 1.7, 28.0),
    blue_beacon([-49.0, 47.0], 18.0, 1.5, 24.0),
    lava_beacon([75.0, -38.0], -20.0, 1.4, 22.0),
    blue_beacon([5.0, -63.0], 4.0, 1.6, 27.0),
    lava_beacon([-4.0, 58.0], -9.0, 1.5, 25.0),
];

pub(super) fn add_rift_beacon_layers(build: &mut CompositionBuild) -> Result<(), EngineError> {
    let start_primitives = build.mesh_primitives;
    for beacon in RIFT_BEACONS {
        add_rift_beacon(build, beacon)?;
    }
    if build.mesh_primitives <= start_primitives {
        return invalid_composition("rift_beacons", "rift beacons added no primitives");
    }
    Ok(())
}

pub(super) fn rift_beacon_map_points() -> Vec<EditorWorldMapPoint> {
    RIFT_BEACONS
        .iter()
        .map(|beacon| EditorWorldMapPoint {
            kind: beacon.kind.to_string(),
            world_xz: beacon.base_xz,
            radius: (beacon.width * 2.8).max(3.5),
        })
        .collect()
}

fn add_rift_beacon(build: &mut CompositionBuild, beacon: RiftBeacon) -> Result<(), EngineError> {
    let base_y = terrain_height_at(beacon.base_xz[0], beacon.base_xz[1]) + 0.6;
    let base = Vec3::new(beacon.base_xz[0], base_y, beacon.base_xz[1]);
    let yaw = beacon.yaw_degrees.to_radians();
    let side = Vec3::new(yaw.cos(), 0.0, -yaw.sin()) * (beacon.width * 0.5);
    let up = Vec3::Y * beacon.height;
    let center = base + up * 0.48;
    let inner = beacon_inner_color(beacon.color);
    let outer = beacon_outer_color(beacon.color);

    push_triangle_colored(
        build,
        [base - side, base + side, center],
        [outer, outer, inner],
        glow_pbr(),
    )?;
    push_triangle_colored(
        build,
        [base + side, base - side, base + up],
        [outer, outer, outer],
        glow_pbr(),
    )?;
    build.mesh_primitives += 1;
    Ok(())
}

fn push_triangle_colored(
    build: &mut CompositionBuild,
    mut points: [Vec3; 3],
    mut colors: [[f32; 4]; 3],
    pbr: [f32; 4],
) -> Result<(), EngineError> {
    let mut normal = (points[1] - points[0])
        .cross(points[2] - points[0])
        .normalize_or_zero();
    if normal.y < -0.05 {
        points.swap(1, 2);
        colors.swap(1, 2);
        normal = -normal;
    }
    if !normal.is_finite() || normal == Vec3::ZERO {
        return invalid_composition("rift_beacons.normals", "rift beacon triangle is degenerate");
    }
    let base = checked_vertex_base(build.vertices.len())?;
    for index in 0..3 {
        build.vertices.push(vertex(
            points[index],
            normal,
            WHITE_ATLAS_UV,
            colors[index],
            pbr,
        )?);
    }
    build.indices.extend([base, base + 1, base + 2]);
    Ok(())
}

fn vertex(
    position: Vec3,
    normal: Vec3,
    uv: [f32; 2],
    color: [f32; 4],
    pbr: [f32; 4],
) -> Result<EditorWorldVertex, EngineError> {
    if !position.is_finite()
        || !normal.is_finite()
        || !Vec2::from_array(uv).is_finite()
        || color.iter().any(|value| !value.is_finite())
        || pbr.iter().any(|value| !value.is_finite())
    {
        return invalid_composition("rift_beacons.vertex", "rift beacon vertex is invalid");
    }
    Ok(EditorWorldVertex::new(
        position.to_array(),
        normal.to_array(),
        orthogonal_tangent(normal)?,
        uv,
        color,
        pbr,
    ))
}

fn orthogonal_tangent(normal: Vec3) -> Result<[f32; 4], EngineError> {
    let reference = if normal.y.abs() < 0.9 {
        Vec3::Y
    } else {
        Vec3::X
    };
    let tangent = reference.cross(normal).normalize_or_zero();
    if !tangent.is_finite() || tangent == Vec3::ZERO {
        return invalid_composition(
            "rift_beacons.tangent",
            "failed to derive tangent from beacon normal",
        );
    }
    Ok(tangent.extend(1.0).to_array())
}

fn checked_vertex_base(len: usize) -> Result<u32, EngineError> {
    u32::try_from(len).map_err(|_| EngineError::UiRenderInvalidConfig {
        field: "editor.asset_scene.composition.rift_beacons.vertex_count".to_string(),
        reason: "rift beacons exceed u32 index space".to_string(),
    })
}

const fn blue_beacon(base_xz: [f32; 2], yaw_degrees: f32, width: f32, height: f32) -> RiftBeacon {
    RiftBeacon {
        kind: "ed11_blue_rift_beacon",
        base_xz,
        yaw_degrees,
        width,
        height,
        color: [0.05, 0.68, 1.55, 3.20],
    }
}

const fn lava_beacon(base_xz: [f32; 2], yaw_degrees: f32, width: f32, height: f32) -> RiftBeacon {
    RiftBeacon {
        kind: "ed11_lava_rift_beacon",
        base_xz,
        yaw_degrees,
        width,
        height,
        color: [1.68, 0.42, 0.08, 2.85],
    }
}

fn beacon_inner_color(color: [f32; 4]) -> [f32; 4] {
    [
        (color[0] * 1.18).min(2.0),
        (color[1] * 1.16).min(2.0),
        (color[2] * 1.12).min(2.0),
        (color[3] * 1.08).min(4.0),
    ]
}

fn beacon_outer_color(color: [f32; 4]) -> [f32; 4] {
    [color[0] * 0.48, color[1] * 0.50, color[2] * 0.52, 0.0]
}

const fn glow_pbr() -> [f32; 4] {
    [0.0, 0.42, 0.0, 0.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rift_beacon_layers_add_blue_and_lava_focal_primitives() {
        let mut build = CompositionBuild::default();
        add_rift_beacon_layers(&mut build).unwrap();

        assert_eq!(build.mesh_primitives, RIFT_BEACONS.len() as u32);
        assert_eq!(build.indices.len(), RIFT_BEACONS.len() * 6);
        assert!(build.vertices.iter().any(|vertex| {
            vertex.color_emissive[2] > vertex.color_emissive[0] && vertex.color_emissive[3] >= 3.0
        }));
        assert!(build.vertices.iter().any(|vertex| {
            vertex.color_emissive[0] > vertex.color_emissive[2] && vertex.color_emissive[3] >= 2.8
        }));
        let points = rift_beacon_map_points();
        assert_eq!(points.len(), RIFT_BEACONS.len());
        assert!(
            points
                .iter()
                .any(|point| point.kind == "ed11_blue_rift_beacon")
        );
        assert!(
            points
                .iter()
                .any(|point| point.kind == "ed11_lava_rift_beacon")
        );
    }
}
