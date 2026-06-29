use litd_engine::{
    EngineError,
    math::{Vec2, Vec3},
    render::editor_world::EditorWorldVertex,
};

use crate::asset_scene::EditorWorldMapPoint;

use super::{
    architecture::architecture_placements,
    citadel::citadel_placements,
    depth_clusters::depth_cluster_placements,
    dressing::dressing_placements,
    geometry::{AssetPlacement, CompositionBuild},
    gothic::gothic_placements,
    invalid_composition,
    kenney::kenney_skyline_placements,
    placements::asset_placements,
    polyhaven::polyhaven_placements,
    selection::selection_halo_map_points,
    terrain::{ISLAND_X_RADIUS, ISLAND_Z_RADIUS, PATH_SURFACES, RIFT_SURFACES, terrain_height_at},
    village::village_placements,
};

const WHITE_ATLAS_UV: [f32; 2] = [0.015, 0.015];
const GOLDEN_ANGLE: f32 = 2.399_963_1;
const MAX_PATCH_CLUMPS: u32 = 32;

#[derive(Debug, Clone, Copy)]
pub(super) struct FoliagePatch {
    center_xz: [f32; 2],
    radius: f32,
    clumps: u32,
    yaw_degrees: f32,
    height: f32,
    color: [f32; 4],
}

#[cfg(test)]
const FOLIAGE_PATCH_COUNT: usize = FOLIAGE_PATCHES.len();

const FOLIAGE_PATCHES: [FoliagePatch; 18] = [
    patch([-68.0, 8.0], 4.0, 10, 12.0, 1.70, [0.13, 0.18, 0.13, 0.0]),
    patch([-76.0, -8.0], 4.2, 10, -22.0, 1.95, [0.18, 0.15, 0.11, 0.0]),
    patch([-8.0, 55.0], 4.2, 12, 36.0, 1.55, [0.11, 0.16, 0.14, 0.0]),
    patch([-35.0, -50.0], 4.0, 12, 78.0, 1.45, [0.15, 0.18, 0.12, 0.0]),
    patch([-16.0, 52.0], 4.2, 12, -48.0, 1.60, [0.17, 0.14, 0.10, 0.0]),
    patch([21.0, 51.0], 4.6, 14, 18.0, 1.70, [0.13, 0.17, 0.13, 0.0]),
    patch([40.0, 39.0], 5.0, 16, -62.0, 1.82, [0.18, 0.16, 0.11, 0.0]),
    patch([56.0, 8.0], 4.2, 12, 45.0, 1.50, [0.12, 0.17, 0.14, 0.0]),
    patch([63.0, -9.0], 4.4, 12, 88.0, 1.62, [0.18, 0.14, 0.10, 0.0]),
    patch([38.0, -39.0], 5.4, 17, -18.0, 1.95, [0.13, 0.17, 0.15, 0.0]),
    patch([52.0, -40.0], 4.2, 12, 64.0, 1.75, [0.16, 0.14, 0.11, 0.0]),
    patch(
        [-17.0, -51.0],
        4.6,
        14,
        -36.0,
        1.65,
        [0.12, 0.16, 0.13, 0.0],
    ),
    patch([-48.0, -41.0], 5.0, 14, 28.0, 1.82, [0.18, 0.15, 0.10, 0.0]),
    patch([-65.0, -4.0], 3.8, 10, 70.0, 1.35, [0.10, 0.15, 0.13, 0.0]),
    patch([31.0, 52.0], 3.6, 10, -9.0, 1.42, [0.16, 0.13, 0.10, 0.0]),
    patch([38.0, -3.0], 3.8, 10, 24.0, 1.48, [0.11, 0.16, 0.14, 0.0]),
    patch([74.0, -2.0], 3.4, 9, -74.0, 1.40, [0.14, 0.16, 0.11, 0.0]),
    patch([77.0, 5.0], 3.4, 8, 10.0, 1.52, [0.18, 0.13, 0.09, 0.0]),
];

pub(super) fn add_foliage_layer(build: &mut CompositionBuild) -> Result<(), EngineError> {
    let start_primitives = build.mesh_primitives;
    for patch in FOLIAGE_PATCHES {
        add_patch(build, patch)?;
    }
    if build.mesh_primitives <= start_primitives {
        return invalid_composition("foliage", "ED11 foliage layer added no primitives");
    }
    Ok(())
}

pub(super) fn foliage_map_points() -> Vec<EditorWorldMapPoint> {
    FOLIAGE_PATCHES
        .iter()
        .map(|patch| EditorWorldMapPoint {
            kind: "ed11_foliage_patch".to_string(),
            world_xz: patch.center_xz,
            radius: patch.radius,
        })
        .collect()
}

fn add_patch(build: &mut CompositionBuild, patch: FoliagePatch) -> Result<(), EngineError> {
    validate_patch(patch)?;
    let mut placed = 0;
    let candidates = MAX_PATCH_CLUMPS * 8;
    for index in 0..candidates {
        if placed == patch.clumps {
            break;
        }
        let xz = candidate_xz(patch, index);
        if foliage_suppressed_at(xz) {
            continue;
        }
        add_clump(build, patch, xz, placed)?;
        placed += 1;
    }
    if placed != patch.clumps {
        return invalid_composition(
            "foliage.placement",
            format!(
                "foliage patch at {:.1},{:.1} placed {placed}/{} clumps after suppression",
                patch.center_xz[0], patch.center_xz[1], patch.clumps
            ),
        );
    }
    build.mesh_primitives += 1;
    Ok(())
}

fn add_clump(
    build: &mut CompositionBuild,
    patch: FoliagePatch,
    xz: [f32; 2],
    ordinal: u32,
) -> Result<(), EngineError> {
    let base_y = terrain_height_at(xz[0], xz[1]) + 0.08;
    let scale = 0.74 + ((ordinal * 17 + 5) % 19) as f32 * 0.026;
    let height = patch.height * scale;
    let width = height * 0.30;
    let yaw = (patch.yaw_degrees.to_radians() + ordinal as f32 * 0.82) % std::f32::consts::TAU;
    add_billboard_pair(
        build,
        Vec3::new(xz[0], base_y, xz[1]),
        yaw,
        width,
        height,
        patch.color,
    )
}

fn add_billboard_pair(
    build: &mut CompositionBuild,
    root: Vec3,
    yaw: f32,
    width: f32,
    height: f32,
    color: [f32; 4],
) -> Result<(), EngineError> {
    push_vertical_quad(build, root, yaw, width, height, color)?;
    push_vertical_quad(
        build,
        root,
        yaw + std::f32::consts::FRAC_PI_2,
        width * 0.82,
        height * 0.92,
        twig_color(color),
    )
}

fn push_vertical_quad(
    build: &mut CompositionBuild,
    root: Vec3,
    yaw: f32,
    width: f32,
    height: f32,
    color: [f32; 4],
) -> Result<(), EngineError> {
    let side = Vec3::new(yaw.cos(), 0.0, yaw.sin()) * width;
    let lean = Vec3::new((yaw * 1.7).sin(), 0.0, (yaw * 1.3).cos()) * (height * 0.16);
    let top = root + Vec3::Y * height + lean;
    let mid = root + Vec3::Y * (height * 0.48) - lean * 0.22;
    push_triangle(build, [root - side, root + side, mid], twig_color(color))?;
    push_triangle(build, [root + side, top, mid], color)
}

fn push_triangle(
    build: &mut CompositionBuild,
    mut points: [Vec3; 3],
    color: [f32; 4],
) -> Result<(), EngineError> {
    let mut normal = (points[1] - points[0])
        .cross(points[2] - points[0])
        .normalize_or_zero();
    if normal.y < -0.05 {
        points.swap(1, 2);
        normal = -normal;
    }
    if !normal.is_finite() || normal == Vec3::ZERO {
        return invalid_composition("foliage.normals", "foliage triangle is degenerate");
    }
    let base = checked_vertex_base(build.vertices.len())?;
    for point in points {
        build.vertices.push(vertex(point, normal, color)?);
    }
    build.indices.extend([base, base + 1, base + 2]);
    Ok(())
}

fn vertex(position: Vec3, normal: Vec3, color: [f32; 4]) -> Result<EditorWorldVertex, EngineError> {
    if !position.is_finite() || !normal.is_finite() || color.iter().any(|value| !value.is_finite())
    {
        return invalid_composition("foliage.vertex", "foliage vertex contains invalid data");
    }
    Ok(EditorWorldVertex::new(
        position.to_array(),
        normal.to_array(),
        orthogonal_tangent(normal)?,
        WHITE_ATLAS_UV,
        color,
        [0.0, 0.92, 0.35, -1.0],
    ))
}

fn validate_patch(patch: FoliagePatch) -> Result<(), EngineError> {
    if patch.center_xz.iter().any(|value| !value.is_finite())
        || !patch.radius.is_finite()
        || !patch.height.is_finite()
        || patch.color.iter().any(|value| !value.is_finite())
        || patch.radius <= 0.0
        || patch.height <= 0.0
        || patch.clumps == 0
        || patch.clumps > MAX_PATCH_CLUMPS
    {
        return invalid_composition(
            "foliage.patch",
            "foliage patches require finite center/radius/height/color and bounded clumps",
        );
    }
    if !compatible_ground_at(patch.center_xz) {
        return invalid_composition(
            "foliage.patch",
            format!(
                "foliage patch center {:.1},{:.1} is outside compatible terrain",
                patch.center_xz[0], patch.center_xz[1]
            ),
        );
    }
    Ok(())
}

fn candidate_xz(patch: FoliagePatch, index: u32) -> [f32; 2] {
    let radial_seed = ((index * 37 + 11) % 101) as f32 / 100.0;
    let radius = patch.radius * (0.18 + 0.82 * radial_seed.sqrt());
    let angle = patch.yaw_degrees.to_radians() + index as f32 * GOLDEN_ANGLE;
    [
        patch.center_xz[0] + angle.cos() * radius,
        patch.center_xz[1] + angle.sin() * radius,
    ]
}

fn foliage_suppressed_at(xz: [f32; 2]) -> bool {
    !compatible_ground_at(xz)
        || PATH_SURFACES
            .iter()
            .any(|surface| point_in_surface(*surface, xz, 2.4))
        || RIFT_SURFACES
            .iter()
            .any(|rift| point_in_surface(rift.surface, xz, 2.8))
        || selection_halo_map_points()
            .iter()
            .any(|point| point_in_circle(xz, point.world_xz, point.radius + 1.8))
        || blocked_by_authored_placements(xz)
}

fn compatible_ground_at(xz: [f32; 2]) -> bool {
    if xz.iter().any(|value| !value.is_finite()) {
        return false;
    }
    let radius = ((xz[0] / ISLAND_X_RADIUS).powi(2) + (xz[1] / ISLAND_Z_RADIUS).powi(2)).sqrt();
    radius <= 0.88
}

fn blocked_by_authored_placements(xz: [f32; 2]) -> bool {
    asset_placements()
        .iter()
        .any(|placement| asset_blocks_foliage(*placement, xz))
        || architecture_placements()
            .iter()
            .any(|placement| point_in_circle(xz, placement.translation_xz(), placement.map_radius))
        || citadel_placements()
            .iter()
            .any(|placement| point_in_circle(xz, placement.translation_xz(), placement.map_radius))
        || village_placements()
            .iter()
            .any(|placement| point_in_circle(xz, placement.translation_xz(), placement.map_radius))
        || kenney_skyline_placements()
            .iter()
            .any(|placement| point_in_circle(xz, placement.translation_xz(), placement.map_radius))
        || gothic_placements()
            .iter()
            .any(|placement| point_in_circle(xz, placement.translation_xz(), placement.map_radius))
        || polyhaven_placements()
            .iter()
            .any(|placement| polyhaven_blocks_foliage(*placement, xz))
        || depth_cluster_placements()
            .iter()
            .any(|placement| point_in_circle(xz, placement.translation_xz(), placement.map_radius))
        || dressing_placements()
            .iter()
            .any(|placement| point_in_circle(xz, placement.translation_xz(), placement.map_radius))
}

fn asset_blocks_foliage(placement: AssetPlacement, xz: [f32; 2]) -> bool {
    let radius = if placement.file_name.contains("Grass")
        || placement.file_name.contains("Fern")
        || placement.file_name.contains("Plant")
        || placement.file_name.contains("Flower")
        || placement.file_name.contains("Bush")
        || placement.file_name.contains("Mushroom")
    {
        placement.scale * 1.2
    } else {
        placement.scale * 2.8
    };
    point_in_circle(
        xz,
        [placement.translation[0], placement.translation[2]],
        radius,
    )
}

fn polyhaven_blocks_foliage(placement: super::polyhaven::PolyhavenPlacement, xz: [f32; 2]) -> bool {
    let radius = placement.map_radius.min(placement.scale * 4.0 + 4.0);
    point_in_circle(xz, placement.translation_xz(), radius)
}

fn point_in_surface(
    surface: super::terrain::TerrainSurfaceQuad,
    xz: [f32; 2],
    margin: f32,
) -> bool {
    let yaw = surface.yaw_degrees.to_radians();
    let forward = Vec2::new(yaw.sin(), yaw.cos());
    let side = Vec2::new(forward.y, -forward.x);
    let delta = Vec2::new(xz[0] - surface.center_xz[0], xz[1] - surface.center_xz[1]);
    delta.dot(forward).abs() <= surface.half_length + margin
        && delta.dot(side).abs() <= surface.half_width + margin
}

fn point_in_circle(xz: [f32; 2], center: [f32; 2], radius: f32) -> bool {
    let delta = Vec2::new(xz[0] - center[0], xz[1] - center[1]);
    delta.length_squared() <= radius * radius
}

fn twig_color(color: [f32; 4]) -> [f32; 4] {
    [color[0] * 0.72, color[1] * 0.76, color[2] * 0.70, color[3]]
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
            "foliage.tangent",
            "failed to derive tangent from foliage normal",
        );
    }
    Ok(tangent.extend(1.0).to_array())
}

fn checked_vertex_base(len: usize) -> Result<u32, EngineError> {
    u32::try_from(len).map_err(|_| EngineError::UiRenderInvalidConfig {
        field: "editor.asset_scene.composition.foliage.vertex_count".to_string(),
        reason: "foliage exceeds u32 index space".to_string(),
    })
}

trait PlacementFootprint {
    fn translation_xz(&self) -> [f32; 2];
}

macro_rules! placement_footprint {
    ($type:ty) => {
        impl PlacementFootprint for $type {
            fn translation_xz(&self) -> [f32; 2] {
                [self.translation[0], self.translation[2]]
            }
        }
    };
}

placement_footprint!(super::architecture::ArchitecturePlacement);
placement_footprint!(super::citadel::CitadelPlacement);
placement_footprint!(super::depth_clusters::DepthClusterPlacement);
placement_footprint!(super::dressing::DressingPlacement);
placement_footprint!(super::gothic::GothicPlacement);
placement_footprint!(super::kenney::KenneyPlacement);
placement_footprint!(super::polyhaven::PolyhavenPlacement);
placement_footprint!(super::village::VillagePlacement);

const fn patch(
    center_xz: [f32; 2],
    radius: f32,
    clumps: u32,
    yaw_degrees: f32,
    height: f32,
    color: [f32; 4],
) -> FoliagePatch {
    FoliagePatch {
        center_xz,
        radius,
        clumps,
        yaw_degrees,
        height,
        color,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foliage_layer_places_bounded_suppressed_clumps() {
        let mut build = CompositionBuild::default();
        add_foliage_layer(&mut build).unwrap();

        let configured_clumps = FOLIAGE_PATCHES
            .iter()
            .map(|patch| patch.clumps as usize)
            .sum::<usize>();
        assert_eq!(build.mesh_primitives, FOLIAGE_PATCH_COUNT as u32);
        assert_eq!(build.indices.len(), configured_clumps * 12);
        assert_eq!(build.vertices.len(), configured_clumps * 12);
        assert!(build.indices.len() / 3 < 1_200);
        assert_eq!(foliage_map_points().len(), FOLIAGE_PATCH_COUNT);
        assert!(
            foliage_map_points()
                .iter()
                .all(|point| point.kind == "ed11_foliage_patch")
        );
        for vertex in build.vertices {
            assert!(vertex.position.iter().all(|value| value.is_finite()));
            assert!(vertex.normal.iter().all(|value| value.is_finite()));
        }
    }
}
