//! Headless GPU pixel-level FSV for the concealment VFX pack (#1627, #800).
//!
//! Renders all ten concealment effects to an offscreen render target on a real
//! wgpu device, reads the pixels back, and asserts each effect's per-stripe
//! signature. Runs in the normal test gate (this box has a real GPU); if no
//! adapter exists the render fails loud rather than silently passing.

use crate::EngineError;
use crate::gpu::GpuContext;
use crate::render::concealment::{
    ConcealmentParamValue, ConcealmentStateReadback, ConcealmentVfxState, default_material,
    render_concealment_gallery_gpu_with_context, render_concealment_materials_gpu,
};

const W: u32 = 640;
const H: u32 = 128;

fn context() -> GpuContext {
    pollster::block_on(GpuContext::new_headless()).expect("headless GPU context")
}

fn state<'a>(
    states: &'a [ConcealmentStateReadback],
    s: ConcealmentVfxState,
) -> &'a ConcealmentStateReadback {
    states
        .iter()
        .find(|entry| entry.state_id == s.id())
        .unwrap_or_else(|| panic!("missing readback for {}", s.id()))
}

#[test]
fn gpu_gallery_renders_ten_distinct_effects() {
    let ctx = context();
    let frame =
        pollster::block_on(render_concealment_gallery_gpu_with_context(&ctx, W, H)).unwrap();

    assert_eq!(frame.stats.gpu_context_id, ctx.context_id());
    assert_eq!(frame.stats.state_count, 10);
    assert_eq!(frame.stats.draw_calls, 10);
    assert_eq!(frame.stats.executed_fragment_entries.len(), 10);
    assert_eq!(frame.image.width, W);
    assert_eq!(frame.image.height, H);
    // Every effect must produce visually distinct pixels.
    assert_eq!(
        frame.stats.distinct_region_checksums, 10,
        "two concealment effects rendered identical pixels"
    );

    let states = &frame.stats.states;

    // Camouflage: opaque body override, fully covering its stripe.
    let camo = state(states, ConcealmentVfxState::CamouflageBlend);
    assert!(
        camo.metrics.alpha_opaque_ratio > 0.98,
        "camo opaque={}",
        camo.metrics.alpha_opaque_ratio
    );
    assert!(camo.metrics.nonblack_ratio > 0.98);

    // Shadow-crouch is an opaque in-place override (sinks toward ambient).
    let shadow = state(states, ConcealmentVfxState::ShadowCrouchDarken);
    assert!(shadow.metrics.alpha_opaque_ratio > 0.98);

    // Shimmer returns opaque alpha (clearly-detected observer view).
    let shimmer = state(states, ConcealmentVfxState::DetectedShimmer);
    assert!(shimmer.metrics.alpha_opaque_ratio > 0.98);

    // Materialize/treeform default to fully-formed (progress=1): opaque.
    let materialize = state(states, ConcealmentVfxState::MaterializeTransition);
    assert!(materialize.metrics.alpha_opaque_ratio > 0.90);
    let treeform = state(states, ConcealmentVfxState::TreeformSwap);
    assert!(treeform.metrics.alpha_opaque_ratio > 0.90);

    // Faerie fire is a green rim outline: the green channel clearly leads red
    // and is never below blue (the bright rim can push both g and b to
    // saturation at the extreme silhouette, but green always leads).
    let fire = state(states, ConcealmentVfxState::FaerieFireOutline);
    assert!(
        fire.metrics.avg_g > fire.metrics.avg_r * 1.2 && fire.metrics.avg_g >= fire.metrics.avg_b,
        "faerie fire not green-dominant: {:?}",
        fire.metrics
    );

    // Duo-dimension is edge-on: mostly transparent with a thin bright seam line.
    let duo = state(states, ConcealmentVfxState::DuoDimensionFlatten);
    assert!(
        duo.metrics.alpha_opaque_ratio < 0.30,
        "duo should be mostly transparent, opaque={}",
        duo.metrics.alpha_opaque_ratio
    );
    assert!(
        duo.metrics.max_luma > 0.30,
        "duo seam not bright: {}",
        duo.metrics.max_luma
    );

    // Denial cloud is a partial-coverage volumetric: never a solid opaque fill.
    let denial = state(states, ConcealmentVfxState::DenialVolume);
    assert!(
        denial.metrics.alpha_opaque_ratio < 0.90,
        "denial should be partial coverage, opaque={}",
        denial.metrics.alpha_opaque_ratio
    );

    println!(
        "ISSUE1627_GPU_FSV adapter='{}' backend={} distinct_regions={} output_checksum={} camo_opaque={:.3} shimmer_opaque={:.3} fire_rgb=({:.3},{:.3},{:.3}) duo_opaque={:.3} duo_maxluma={:.3} denial_opaque={:.3}",
        frame.stats.adapter_name,
        frame.stats.backend,
        frame.stats.distinct_region_checksums,
        frame.stats.output_checksum,
        camo.metrics.alpha_opaque_ratio,
        shimmer.metrics.alpha_opaque_ratio,
        fire.metrics.avg_r,
        fire.metrics.avg_g,
        fire.metrics.avg_b,
        duo.metrics.alpha_opaque_ratio,
        duo.metrics.max_luma,
        denial.metrics.alpha_opaque_ratio,
    );
}

#[test]
fn gpu_edge_empty_materials_fails_loud() {
    let ctx = context();
    let err = pollster::block_on(render_concealment_materials_gpu(&ctx, W, H, &[])).unwrap_err();
    match err {
        EngineError::ConcealmentVfxInvalidConfig { field, .. } => assert_eq!(field, "materials"),
        other => panic!("expected ConcealmentVfxInvalidConfig, got {other:?}"),
    }
}

#[test]
fn gpu_edge_invalid_drive_fails_loud_before_render() {
    let ctx = context();
    let mut material = default_material(ConcealmentVfxState::CamouflageBlend);
    // Out-of-range scalar (blend_strength is 0..=1) must be rejected loudly.
    material.values.insert(
        "blend_strength".to_string(),
        ConcealmentParamValue::Scalar(9.0),
    );
    let err =
        pollster::block_on(render_concealment_materials_gpu(&ctx, W, H, &[material])).unwrap_err();
    match err {
        EngineError::ConcealmentVfxInvalidConfig { state, field, .. } => {
            assert_eq!(state, "camouflage_blend");
            assert_eq!(field, "blend_strength");
        }
        other => panic!("expected ConcealmentVfxInvalidConfig, got {other:?}"),
    }
}

#[test]
fn gpu_edge_boundary_grow_progress_renders_vanish_to_solid() {
    let ctx = context();
    // Min/max-boundary drive on the treeform grow dissolve, whose coverage is a
    // pure reveal threshold: grow_progress=0.0 must render an (almost) empty
    // stripe (the tree has not grown in), grow_progress=1.0 a solid one.
    let mut gone = default_material(ConcealmentVfxState::TreeformSwap);
    gone.values.insert(
        "grow_progress".to_string(),
        ConcealmentParamValue::Scalar(0.0),
    );
    let mut solid = default_material(ConcealmentVfxState::TreeformSwap);
    solid.values.insert(
        "grow_progress".to_string(),
        ConcealmentParamValue::Scalar(1.0),
    );

    let frame = pollster::block_on(render_concealment_materials_gpu(
        &ctx,
        128,
        64,
        &[gone, solid],
    ))
    .unwrap();
    assert_eq!(frame.stats.state_count, 2);
    let gone_m = &frame.stats.states[0].metrics;
    let solid_m = &frame.stats.states[1].metrics;
    assert!(
        gone_m.nonblack_ratio < 0.10,
        "grow_progress=0 should be near-empty, nonblack={}",
        gone_m.nonblack_ratio
    );
    assert!(
        solid_m.alpha_opaque_ratio > 0.90,
        "grow_progress=1 should be solid, opaque={}",
        solid_m.alpha_opaque_ratio
    );
    println!(
        "ISSUE1627_GPU_EDGE boundary grow0_nonblack={:.3} grow1_opaque={:.3}",
        gone_m.nonblack_ratio, solid_m.alpha_opaque_ratio
    );
}
