use super::*;

#[test]
fn clustered_assignment_separates_directional_from_local_lights() {
    let grid = ClusterGrid::new(
        2,
        1,
        1,
        Vec3::new(-2.0, -1.0, 0.0),
        Vec3::new(2.0, 1.0, 2.0),
        4,
    );
    let lights = vec![
        RenderLight::directional("sun", Vec3::Z, Vec3::ONE, 2.0),
        RenderLight::point("left", Vec3::new(-1.0, 0.0, 1.0), 0.25, Vec3::ONE, 5.0),
        RenderLight::spot(
            "right",
            Vec3::new(1.0, 0.0, 1.0),
            -Vec3::Z,
            0.25,
            SpotCone::new(0.2, 0.5),
            Vec3::ONE,
            5.0,
        ),
    ];

    let assignment = cluster_lights(grid, &lights).unwrap();
    assert_eq!(assignment.directional_light_indices, vec![0]);
    assert_eq!(assignment.cluster_light_indices[0], vec![1]);
    assert_eq!(assignment.cluster_light_indices[1], vec![2]);
    assert_eq!(assignment.total_light_refs(), 2);
}

#[test]
fn clustered_assignment_fails_loud_on_overflow() {
    let grid = ClusterGrid::new(1, 1, 1, Vec3::ZERO, Vec3::splat(2.0), 1);
    let lights = vec![
        RenderLight::point("a", Vec3::ONE, 2.0, Vec3::ONE, 1.0),
        RenderLight::point("b", Vec3::ONE, 2.0, Vec3::ONE, 1.0),
    ];

    match cluster_lights(grid, &lights) {
        Err(EngineError::ClusteredLightingClusterOverflow {
            cluster_index,
            max_lights,
        }) => {
            assert_eq!(cluster_index, 0);
            assert_eq!(max_lights, 1);
        }
        other => panic!("expected cluster overflow, got {other:?}"),
    }
}

#[test]
fn invalid_cluster_grid_is_rejected() {
    let grid = ClusterGrid::new(0, 1, 1, Vec3::ZERO, Vec3::ONE, 4);
    match grid.validate() {
        Err(EngineError::ClusteredLightingInvalidConfig { field, .. }) => {
            assert_eq!(field, "slices");
        }
        other => panic!("expected invalid config, got {other:?}"),
    }
}

#[test]
fn wgsl_contract_contains_compute_kernel_and_culling() {
    assert!(FORWARD_PLUS_WGSL.contains("@compute"));
    assert!(FORWARD_PLUS_WGSL.contains("litd_sphere_intersects_cluster"));
}
