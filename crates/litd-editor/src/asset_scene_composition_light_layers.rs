use litd_engine::{
    EngineError,
    math::{Vec2, Vec3},
    render::editor_world::EditorWorldVertex,
};

use super::{geometry::CompositionBuild, invalid_composition, terrain::terrain_height_at};

const WHITE_ATLAS_UV: [f32; 2] = [0.015, 0.015];
const POOL_SEGMENTS: u32 = 32;

#[derive(Debug, Clone, Copy)]
struct LightPool {
    center_xz: [f32; 2],
    radius_x: f32,
    radius_z: f32,
    yaw_degrees: f32,
    color: [f32; 4],
}

#[derive(Debug, Clone, Copy)]
struct FogVeil {
    center: [f32; 3],
    yaw_degrees: f32,
    width: f32,
    height: f32,
    color: [f32; 4],
}

const LIGHT_POOLS: [LightPool; 8] = [
    warm_pool([1.0, -18.0], 14.0, 5.2, 8.0, 0.34),
    warm_pool([-23.0, -29.0], 8.0, 3.4, -18.0, 0.24),
    warm_pool([24.0, -28.0], 8.0, 3.4, 20.0, 0.24),
    warm_pool([-7.0, -46.0], 7.0, 2.9, -4.0, 0.20),
    warm_pool([-17.0, 12.0], 7.5, 3.0, 86.0, 0.18),
    warm_pool([18.0, 13.0], 7.5, 3.0, 92.0, 0.18),
    warm_pool([7.0, -4.0], 8.0, 3.1, 31.0, 0.22),
    warm_pool([0.0, -34.0], 9.0, 3.2, 0.0, 0.18),
];

const FOG_VEILS: [FogVeil; 9] = [
    veil([-52.0, 15.0, -63.0], 7.0, 22.0, 32.0, 0.20),
    veil([-27.0, 20.0, -71.0], -4.0, 28.0, 40.0, 0.24),
    veil([0.0, 22.0, -76.0], 0.0, 34.0, 44.0, 0.27),
    veil([30.0, 19.0, -70.0], 4.0, 30.0, 39.0, 0.24),
    veil([55.0, 14.0, -60.0], -7.0, 24.0, 31.0, 0.20),
    veil([-77.0, 2.0, 7.0], 72.0, 20.0, 26.0, 0.18),
    veil([78.0, 2.0, 4.0], -70.0, 20.0, 26.0, 0.18),
    veil([-46.0, -8.0, 56.0], -18.0, 18.0, 22.0, 0.17),
    veil([48.0, -8.0, 54.0], 18.0, 18.0, 22.0, 0.17),
];

pub(super) fn add_atmospheric_light_layers(
    build: &mut CompositionBuild,
) -> Result<(), EngineError> {
    let start_primitives = build.mesh_primitives;
    for pool in LIGHT_POOLS {
        add_light_pool(build, pool)?;
    }
    for veil in FOG_VEILS {
        add_fog_veil(build, veil)?;
    }
    if build.mesh_primitives <= start_primitives {
        return invalid_composition(
            "light_layers",
            "atmospheric light layers added no primitives",
        );
    }
    Ok(())
}

fn add_light_pool(build: &mut CompositionBuild, pool: LightPool) -> Result<(), EngineError> {
    let center = pool_point(pool.center_xz, pool, 0.36);
    for segment in 0..POOL_SEGMENTS {
        let a0 = segment as f32 / POOL_SEGMENTS as f32 * std::f32::consts::TAU;
        let a1 = (segment + 1) as f32 / POOL_SEGMENTS as f32 * std::f32::consts::TAU;
        push_triangle(
            build,
            [center, pool_edge(pool, a0), pool_edge(pool, a1)],
            pool.color,
            glow_pbr(),
        )?;
    }
    build.mesh_primitives += 1;
    Ok(())
}

fn add_fog_veil(build: &mut CompositionBuild, veil: FogVeil) -> Result<(), EngineError> {
    let yaw = veil.yaw_degrees.to_radians();
    let side = Vec3::new(yaw.cos(), 0.0, -yaw.sin()) * (veil.width * 0.5);
    let bottom = Vec3::from_array(veil.center) - Vec3::Y * (veil.height * 0.5);
    let top = bottom + Vec3::Y * veil.height;
    push_quad(
        build,
        [bottom - side, bottom + side, top + side, top - side],
        veil.color,
        fog_pbr(),
    )?;
    build.mesh_primitives += 1;
    Ok(())
}

fn pool_edge(pool: LightPool, angle: f32) -> Vec3 {
    let yaw = pool.yaw_degrees.to_radians();
    let forward = Vec2::new(yaw.sin(), yaw.cos());
    let side = Vec2::new(forward.y, -forward.x);
    let offset = side * angle.cos() * pool.radius_x + forward * angle.sin() * pool.radius_z;
    let center = Vec2::from_array(pool.center_xz);
    pool_point((center + offset).to_array(), pool, 0.30)
}

fn pool_point(xz: [f32; 2], pool: LightPool, y_offset: f32) -> Vec3 {
    let y = terrain_height_at(xz[0], xz[1]) + y_offset + pool.color[3] * 0.035;
    Vec3::new(xz[0], y, xz[1])
}

fn push_quad(
    build: &mut CompositionBuild,
    points: [Vec3; 4],
    color: [f32; 4],
    pbr: [f32; 4],
) -> Result<(), EngineError> {
    push_triangle(build, [points[0], points[1], points[2]], color, pbr)?;
    push_triangle(build, [points[0], points[2], points[3]], color, pbr)
}

fn push_triangle(
    build: &mut CompositionBuild,
    mut points: [Vec3; 3],
    color: [f32; 4],
    pbr: [f32; 4],
) -> Result<(), EngineError> {
    let mut normal = (points[1] - points[0])
        .cross(points[2] - points[0])
        .normalize_or_zero();
    if normal.y < 0.0 {
        points.swap(1, 2);
        normal = -normal;
    }
    if !normal.is_finite() || normal == Vec3::ZERO {
        return invalid_composition("light_layers.normals", "light layer triangle is degenerate");
    }
    let base = checked_vertex_base(build.vertices.len())?;
    for point in points {
        build
            .vertices
            .push(vertex(point, normal, WHITE_ATLAS_UV, color, pbr)?);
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
        return invalid_composition("light_layers.vertex", "light layer vertex is invalid");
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
            "light_layers.tangent",
            "failed to derive tangent from normal",
        );
    }
    Ok(tangent.extend(1.0).to_array())
}

fn checked_vertex_base(len: usize) -> Result<u32, EngineError> {
    u32::try_from(len).map_err(|_| EngineError::UiRenderInvalidConfig {
        field: "editor.asset_scene.composition.light_layers.vertex_count".to_string(),
        reason: "light layers exceed u32 index space".to_string(),
    })
}

const fn warm_pool(
    center_xz: [f32; 2],
    radius_x: f32,
    radius_z: f32,
    yaw_degrees: f32,
    strength: f32,
) -> LightPool {
    LightPool {
        center_xz,
        radius_x,
        radius_z,
        yaw_degrees,
        color: [0.74, 0.30, 0.09, strength],
    }
}

const fn veil(
    center: [f32; 3],
    yaw_degrees: f32,
    width: f32,
    height: f32,
    strength: f32,
) -> FogVeil {
    FogVeil {
        center,
        yaw_degrees,
        width,
        height,
        color: [0.035, 0.105, 0.210, strength],
    }
}

const fn glow_pbr() -> [f32; 4] {
    [0.0, 0.50, 0.0, 0.0]
}

const fn fog_pbr() -> [f32; 4] {
    [0.0, 0.82, 0.0, 0.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atmospheric_light_layers_add_bounded_renderable_primitives() {
        let mut build = CompositionBuild::default();
        add_atmospheric_light_layers(&mut build).unwrap();

        assert_eq!(
            build.mesh_primitives,
            (LIGHT_POOLS.len() + FOG_VEILS.len()) as u32
        );
        assert_eq!(build.indices.len() % 3, 0);
        assert!(build.vertices.len() < 1_400);
        assert!(
            build
                .vertices
                .iter()
                .any(|vertex| vertex.color_emissive[3] >= 0.30)
        );
    }
}
