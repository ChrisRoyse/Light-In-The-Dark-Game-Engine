use super::*;
use crate::{
    math::{Aabb, Vec2, Vec3},
    render::{
        batching::{HzbOccluder, ScreenRect},
        hiz_pyramid::{DepthBuffer, HiZPyramid},
        two_phase_raster::ColorTarget,
    },
};

fn wide_frustum() -> Frustum {
    Frustum::orthographic(
        Aabb::new(
            Vec3::new(-100.0, -100.0, -100.0),
            Vec3::new(100.0, 100.0, 100.0),
        )
        .unwrap(),
    )
    .unwrap()
}

fn inst(id: u64, mesh: &str, rect: (f32, f32, f32, f32), depth: f32) -> RenderInstance {
    RenderInstance {
        id,
        mesh_id: mesh.to_string(),
        material_id: "mat".to_string(),
        world_bounds: Aabb::from_center_half_extents(Vec3::new(0.0, 0.0, 5.0), Vec3::splat(0.4))
            .unwrap(),
        screen_rect: ScreenRect::new(Vec2::new(rect.0, rect.1), Vec2::new(rect.2, rect.3)).unwrap(),
        nearest_depth: depth,
        index_count: 6,
    }
}

fn settings(sub: DrawSubmission) -> TwoPhaseSettings {
    TwoPhaseSettings {
        batching: BatchingSettings {
            hzb_enabled: true,
            occlusion_bias: 0.001,
            max_draw_batches: 64,
        },
        submission: sub,
        hiz_width: 64,
        hiz_height: 64,
    }
}

#[test]
fn hiz_pyramid_is_a_max_reduction() {
    let mut buf = DepthBuffer::new_far(2, 2);
    buf.raster_rect(
        ScreenRect::new(Vec2::new(0.0, 0.0), Vec2::new(0.5, 0.5)).unwrap(),
        0.2,
    );
    // Only the top-left texel got the 0.2 surface; the rest stay far (1.0).
    let pyr = HiZPyramid::build(&buf);
    assert_eq!(pyr.level_dims(0), (2, 2));
    assert_eq!(pyr.level_count(), 2);
    // Mip 1 (1x1) must hold the MAX of the 2x2 block = 1.0 (the far texels), not the min.
    assert_eq!(pyr.texel(1, 0, 0), 1.0);
    assert_eq!(pyr.texel(0, 0, 0), 0.2);
}

#[test]
fn first_frame_draws_everything() {
    // Empty previous set -> pyramid all-far -> nothing occluded, everything drawn.
    let f = wide_frustum();
    let instances = vec![
        inst(1, "wall", (0.2, 0.2, 0.8, 0.8), 0.3),
        inst(2, "hidden", (0.4, 0.4, 0.6, 0.6), 0.7),
    ];
    let plan = plan_two_phase(settings(DrawSubmission::GpuIndirect), &f, &instances, &[]).unwrap();
    assert_eq!(plan.total_draw_ids, vec![1, 2]);
    assert!(plan.occlusion_culled_ids.is_empty());
    assert_eq!(plan.phase1_draw_ids, Vec::<u64>::new());
    assert_eq!(plan.phase2_draw_ids, vec![1, 2]);
}

#[test]
fn second_frame_culls_object_hidden_behind_wall() {
    let f = wide_frustum();
    // A near wall fully contains a farther hidden object.
    let instances = vec![
        inst(1, "wall", (0.2, 0.2, 0.8, 0.8), 0.3),
        inst(2, "hidden", (0.4, 0.4, 0.6, 0.6), 0.7),
    ];
    // Previous frame: only the wall was visible; the hidden object is entering fresh.
    let plan = plan_two_phase(settings(DrawSubmission::GpuIndirect), &f, &instances, &[1]).unwrap();
    assert_eq!(plan.phase1_draw_ids, vec![1]);
    assert_eq!(plan.occlusion_culled_ids, vec![2]);
    assert!(!plan.phase2_draw_ids.contains(&2));
    assert_eq!(plan.total_draw_ids, vec![1]);
    // The occluded instance appears in NEITHER phase's draw list.
    assert!(!plan.phase1_draw_ids.contains(&2));
}

#[test]
fn disoccluded_object_survives_phase_two() {
    let f = wide_frustum();
    let instances = vec![
        inst(1, "wall", (0.2, 0.2, 0.8, 0.8), 0.3),
        // Object outside the wall's footprint -> not occluded, newly disoccluded.
        inst(2, "open", (0.85, 0.4, 0.95, 0.6), 0.7),
    ];
    let plan = plan_two_phase(settings(DrawSubmission::GpuIndirect), &f, &instances, &[1]).unwrap();
    assert_eq!(plan.phase2_draw_ids, vec![2]);
    assert!(plan.occlusion_culled_ids.is_empty());
    assert_eq!(plan.total_draw_ids, vec![1, 2]);
}

#[test]
fn submission_paths_resolve_identical_sets_and_image() {
    let f = wide_frustum();
    let instances = vec![
        inst(1, "wall", (0.2, 0.2, 0.8, 0.8), 0.3),
        inst(2, "hidden", (0.4, 0.4, 0.6, 0.6), 0.7),
        inst(3, "open", (0.85, 0.4, 0.95, 0.6), 0.6),
    ];
    let gpu = plan_two_phase(settings(DrawSubmission::GpuIndirect), &f, &instances, &[1]).unwrap();
    let cpu = plan_two_phase(
        settings(DrawSubmission::CpuNonIndirect),
        &f,
        &instances,
        &[1],
    )
    .unwrap();

    assert_eq!(gpu.total_draw_ids, cpu.total_draw_ids);

    // GPU path fills indirect commands + count; CPU path fills direct draws.
    assert_eq!(
        gpu.indirect_draw_count as usize,
        gpu.indirect_commands.len()
    );
    assert!(gpu.direct_draws.is_empty());
    assert!(cpu.indirect_commands.is_empty());
    assert_eq!(cpu.indirect_draw_count, 0);
    assert_eq!(cpu.direct_draws, gpu.draw_batches);

    // Image hash of the resolved set is identical across the two submission paths.
    let mut a = ColorTarget::new(64, 64);
    a.rasterize(&instances, &gpu.total_draw_ids);
    let mut b = ColorTarget::new(64, 64);
    b.rasterize(&instances, &cpu.total_draw_ids);
    assert_eq!(a.image_hash(), b.image_hash());
}

#[test]
fn culling_is_image_preserving_vs_brute_force() {
    let f = wide_frustum();
    let instances = vec![
        inst(1, "wall", (0.2, 0.2, 0.8, 0.8), 0.3),
        inst(2, "hidden", (0.4, 0.4, 0.6, 0.6), 0.7),
    ];
    // Two-phase resolved set (hidden object culled).
    let plan = plan_two_phase(settings(DrawSubmission::GpuIndirect), &f, &instances, &[1]).unwrap();
    let mut culled = ColorTarget::new(64, 64);
    culled.rasterize(&instances, &plan.total_draw_ids);
    // Brute force: draw ALL frustum-visible instances (ids 1 and 2).
    let mut brute = ColorTarget::new(64, 64);
    brute.rasterize(&instances, &[1, 2]);
    // Identical: the hidden object is fully behind the wall, so it contributes no pixel.
    assert_eq!(culled.image_hash(), brute.image_hash());
    assert_eq!(plan.total_draw_ids, vec![1]);
}

#[test]
fn stale_previous_id_errors_loud() {
    let f = wide_frustum();
    let instances = vec![inst(1, "wall", (0.2, 0.2, 0.8, 0.8), 0.3)];
    match plan_two_phase(
        settings(DrawSubmission::GpuIndirect),
        &f,
        &instances,
        &[999],
    ) {
        Err(EngineError::BatchingInvalidConfig { field, .. }) => {
            assert_eq!(field, "previous_visible");
        }
        other => panic!("expected loud stale-id error, got {other:?}"),
    }
}

#[test]
fn zero_hiz_dimensions_error_loud() {
    let f = wide_frustum();
    let instances = vec![inst(1, "wall", (0.2, 0.2, 0.8, 0.8), 0.3)];
    let mut s = settings(DrawSubmission::GpuIndirect);
    s.hiz_width = 0;
    match plan_two_phase(s, &f, &instances, &[]) {
        Err(EngineError::BatchingInvalidConfig { field, .. }) => {
            assert_eq!(field, "settings.hiz_dimensions");
        }
        other => panic!("expected loud dimension error, got {other:?}"),
    }
}

#[test]
fn wgsl_shaders_are_embedded() {
    assert!(HIZ_PYRAMID_WGSL.contains("litd_hiz_reduce"));
    assert!(TWO_PHASE_CULL_WGSL.contains("litd_two_phase_cull"));
    assert!(TWO_PHASE_CULL_WGSL.contains("atomicAdd"));
    // Keep the unused-import lint satisfied and document the type is re-exported.
    let _ = std::mem::size_of::<HzbOccluder>();
}
