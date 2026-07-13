//! Full State Verification for #1485 finding 3 (editor-side residual).
//!
//! The editor frame loop used to call `EditorWorldRenderer::prepare_frame`, which builds the
//! allocation-heavy `EditorWorldRenderEvidence` (~25 heap-string clones + several `format!`s)
//! EVERY frame -- but that evidence is only consumed at FSV-snapshot cadence. The editor now calls
//! `prepare_frame_metrics`, which does the IDENTICAL per-frame GPU work and returns only the cheap,
//! all-`Copy` `EditorWorldFrameMetrics`; the full evidence is rebuilt ON DEMAND via
//! `last_frame_evidence` (byte-identical) only when a snapshot actually serializes it.
//!
//! This harness proves that editor-side change against a REAL headless `wgpu` device and the REAL
//! process-global `CountingAllocator` (no mocks). It measures, back-to-back on the same renderer
//! and identical inputs:
//!   1. the per-frame heap allocations of `prepare_frame_metrics` (the editor's new hot path when
//!      no FSV stats are configured), versus
//!   2. `prepare_frame` (the old hot path -- metrics work PLUS the per-frame evidence build),
//! and asserts the evidence build is real allocation waste the editor no longer pays every frame.
//! It independently proves correctness by reading back the on-demand `last_frame_evidence()` and
//! asserting it equals the evidence the old `prepare_frame` path produced for the same inputs.
//!
//! Verdict integrity (#800 sec.2): every acceptance boolean is `assert!`ed before the report is
//! written, so a regression is a non-zero process exit -- never a green report over a broken system.

use std::error::Error;

use litd_engine::{
    frame_alloc::{CountingAllocator, allocation_count},
    fsv_artifacts::begin_issue_run,
    gpu::GpuContext,
    math::Vec3,
    render::editor_world::{
        EditorViewportRect, EditorWorldCameraState, EditorWorldLayerVisibility,
        EditorWorldRenderer, PrepareFrameArgs, PrepareFrameMetricsArgs,
    },
};
use serde_json::json;

// Install the process-global allocation counter so `allocation_count()` observes REAL heap
// activity -- exactly the allocator the editor/game binaries install (`main.rs:41`). Without it the
// counter never moves and any allocation-delta measurement is meaningless.
#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

const SURFACE_WIDTH: u32 = 1920;
const SURFACE_HEIGHT: u32 = 1080;
// Steady-state frames measured per path. Small enough to stay a minimal-sufficient dataset, large
// enough that per-frame OS/GPU scheduling noise averages out and the ~25-alloc evidence build
// dominates the between-path difference.
const MEASURED_FRAMES: u32 = 240;
// Frames run untimed first so lazy pipeline/buffer creation and the one-time depth/post
// `resize_if_needed` allocation are paid before measurement begins.
const WARMUP_FRAMES: u32 = 8;

fn main() -> Result<(), Box<dyn Error>> {
    litd_engine::init_logging();
    pollster::block_on(run())
}

async fn run() -> Result<(), Box<dyn Error>> {
    let fsv = begin_issue_run("issue1485_editor_evidence_alloc")?;

    let context = GpuContext::new_headless().await?;
    let mut renderer = EditorWorldRenderer::new(
        context.device(),
        context.queue(),
        // A standard renderable surface format; headless has no swapchain but the world renderer's
        // HDR-resolve pipeline is built against this format exactly as the editor surface path is.
        wgpu::TextureFormat::Bgra8UnormSrgb,
        SURFACE_WIDTH,
        SURFACE_HEIGHT,
    )?;

    let viewport = EditorViewportRect::new(0, 0, SURFACE_WIDTH, SURFACE_HEIGHT)?;
    let camera = sample_camera();
    let layers = EditorWorldLayerVisibility::default();

    // Warm up BOTH code paths so first-frame lazy work does not skew the measurement.
    for _ in 0..WARMUP_FRAMES {
        renderer.prepare_frame_metrics(metrics_args(&context, viewport, camera, layers))?;
        renderer.prepare_frame(frame_args(&context, viewport, camera, layers))?;
    }

    // Interleaved measurement: each iteration runs the metrics-only path and the full evidence path
    // back-to-back on identical inputs. Since the GPU work is identical, the per-iteration
    // difference isolates the per-frame evidence build the editor now skips.
    let mut metrics_total: u64 = 0;
    let mut evidence_total: u64 = 0;
    let mut min_evidence_extra: u64 = u64::MAX;
    let mut max_metrics_frame: u64 = 0;
    for _ in 0..MEASURED_FRAMES {
        let metrics_delta = measure(|| {
            renderer
                .prepare_frame_metrics(metrics_args(&context, viewport, camera, layers))
                .map(|_| ())
        })?;
        let evidence_delta = measure(|| {
            renderer
                .prepare_frame(frame_args(&context, viewport, camera, layers))
                .map(|_| ())
        })?;
        metrics_total += metrics_delta;
        evidence_total += evidence_delta;
        // The full path must never allocate LESS than the metrics-only path (it does strictly more
        // work); record the minimum extra so we can assert the evidence build ALWAYS costs heap.
        let extra = evidence_delta.saturating_sub(metrics_delta);
        min_evidence_extra = min_evidence_extra.min(extra);
        max_metrics_frame = max_metrics_frame.max(metrics_delta);
    }

    let frames = u64::from(MEASURED_FRAMES);
    let metrics_per_frame = metrics_total as f64 / frames as f64;
    let evidence_per_frame = evidence_total as f64 / frames as f64;
    let saved_per_frame = evidence_per_frame - metrics_per_frame;

    // Correctness: the on-demand evidence rebuilt from the last metrics frame must equal the
    // evidence the old per-frame path produces for the same inputs -- proving the editor's
    // FSV-cadence readback is byte-identical to what it replaced.
    let per_frame_evidence =
        renderer.prepare_frame(frame_args(&context, viewport, camera, layers))?;
    renderer.prepare_frame_metrics(metrics_args(&context, viewport, camera, layers))?;
    let on_demand_evidence = renderer
        .last_frame_evidence()
        .ok_or("last_frame_evidence must be Some immediately after prepare_frame_metrics")?;
    let evidence_identical = on_demand_evidence == per_frame_evidence;

    // Edge cases -- the metrics path must fail LOUD (no silent fallback) on invalid inputs.
    let viewport_edge = fails_loud(|| {
        // Viewport larger than the surface: exceeds the configured render target.
        let bad = EditorViewportRect::new(0, 0, SURFACE_WIDTH + 16, SURFACE_HEIGHT + 16)?;
        renderer
            .prepare_frame_metrics(metrics_args(&context, bad, camera, layers))
            .map(|_| ())
    });
    let camera_edge = fails_loud(|| {
        // Degenerate camera (zero distance): `EditorWorldCameraState::validate` must reject it.
        let bad = EditorWorldCameraState {
            distance: 0.0,
            ..sample_camera()
        };
        renderer
            .prepare_frame_metrics(metrics_args(&context, viewport, bad, layers))
            .map(|_| ())
    });

    // Acceptance verdicts.
    let evidence_costs_allocations = min_evidence_extra > 0;
    let editor_saves_per_frame = evidence_per_frame > metrics_per_frame;
    // A conservative floor: over the whole run the old path allocated at least ~8/frame more than
    // the metrics path. The evidence build is ~25 heap strings; 8 is a wide anti-flake margin.
    let material_saving = (evidence_total.saturating_sub(metrics_total)) >= frames * 8;

    let report = json!({
        "schema": "litd.issue1485.editor_evidence_alloc_fsv.v1",
        "issue": 1485,
        "finding": "3 (editor-side residual)",
        "device": {
            "mode": format!("{:?}", context.mode()),
            "adapter": context.adapter_report().name,
            "backend": context.adapter_report().backend.clone(),
        },
        "workload": {
            "surface": format!("{SURFACE_WIDTH}x{SURFACE_HEIGHT}"),
            "warmup_frames": WARMUP_FRAMES,
            "measured_frames": MEASURED_FRAMES,
            "scene": "EditorWorldRenderer::new default reference scene",
        },
        "measurement": {
            "metrics_path_total_allocs": metrics_total,
            "evidence_path_total_allocs": evidence_total,
            "metrics_allocs_per_frame": metrics_per_frame,
            "evidence_allocs_per_frame": evidence_per_frame,
            "saved_allocs_per_frame": saved_per_frame,
            "min_evidence_extra_allocs_any_frame": min_evidence_extra,
            "max_metrics_frame_allocs": max_metrics_frame,
        },
        "correctness": {
            "on_demand_evidence_equals_per_frame": evidence_identical,
            "scene_name": on_demand_evidence.scene_name,
            "renderer_kind": on_demand_evidence.renderer_kind,
        },
        "edges": {
            "oversized_viewport_fails_loud": viewport_edge,
            "degenerate_camera_fails_loud": camera_edge,
        },
        "verdicts": {
            "evidence_costs_allocations": evidence_costs_allocations,
            "editor_saves_per_frame": editor_saves_per_frame,
            "material_saving_over_run": material_saving,
            "evidence_identical": evidence_identical,
        },
        "research_sources": [
            "https://docs.rs/wgpu/latest/wgpu/struct.Device.html",
            "https://doc.rust-lang.org/std/alloc/trait.GlobalAlloc.html"
        ],
        "sufficiency_argument": "One headless renderer, one default reference scene, and 240 frames per path is the smallest dataset that (a) reaches steady state after 8 warmup frames so the one-time depth/post resize alloc is excluded, and (b) accumulates the ~25-alloc-per-frame evidence build far above per-frame scheduling noise. The metrics and evidence paths do byte-identical GPU work, so the between-path allocation difference is exactly the per-frame evidence build the editor now defers to snapshot cadence; the on-demand readback equality proves that deferral is lossless."
    });

    // Verdict integrity: assert BEFORE writing/printing so a failed verdict is a non-zero exit.
    assert!(
        evidence_costs_allocations,
        "the per-frame evidence build must cost >0 heap allocations on every measured frame (min extra={min_evidence_extra})",
    );
    assert!(
        editor_saves_per_frame,
        "prepare_frame_metrics (editor hot path) must allocate less per frame than prepare_frame: {metrics_per_frame} vs {evidence_per_frame}",
    );
    assert!(
        material_saving,
        "old per-frame evidence build must cost at least 8 allocs/frame more over the run: metrics_total={metrics_total} evidence_total={evidence_total}",
    );
    assert!(
        evidence_identical,
        "on-demand last_frame_evidence() must be byte-identical to the old per-frame evidence",
    );
    assert!(
        viewport_edge,
        "oversized viewport must fail loud, not silently"
    );
    assert!(
        camera_edge,
        "degenerate camera must fail loud, not silently"
    );

    let readback = fsv.write_report(&report)?;
    println!(
        "ISSUE1485_EDITOR_EVIDENCE_ALLOC_FSV report={} report_sha256={} metrics_per_frame={:.2} evidence_per_frame={:.2} saved_per_frame={:.2} min_extra={} evidence_identical={} edges_failed_loud={}",
        readback.path.display(),
        readback.sha256,
        metrics_per_frame,
        evidence_per_frame,
        saved_per_frame,
        min_evidence_extra,
        evidence_identical,
        viewport_edge && camera_edge,
    );
    Ok(())
}

/// Run `frame`, returning the REAL number of heap allocations it performed.
fn measure<F>(frame: F) -> Result<u64, Box<dyn Error>>
where
    F: FnOnce() -> Result<(), litd_engine::EngineError>,
{
    let start = allocation_count();
    frame()?;
    Ok(allocation_count().saturating_sub(start))
}

/// True when `frame` returns an error (fail-loud), false if it wrongly succeeds.
fn fails_loud<F>(frame: F) -> bool
where
    F: FnOnce() -> Result<(), litd_engine::EngineError>,
{
    frame().is_err()
}

fn sample_camera() -> EditorWorldCameraState {
    EditorWorldCameraState {
        target_world: Vec3::ZERO,
        distance: 48.0,
        yaw_degrees: 32.0,
        pitch_degrees: -62.0,
    }
}

fn metrics_args<'a>(
    context: &'a GpuContext,
    viewport: EditorViewportRect,
    camera: EditorWorldCameraState,
    layers: EditorWorldLayerVisibility,
) -> PrepareFrameMetricsArgs<'a> {
    PrepareFrameMetricsArgs {
        device: context.device(),
        queue: context.queue(),
        surface_width: SURFACE_WIDTH,
        surface_height: SURFACE_HEIGHT,
        viewport,
        camera,
        layers,
    }
}

fn frame_args<'a>(
    context: &'a GpuContext,
    viewport: EditorViewportRect,
    camera: EditorWorldCameraState,
    layers: EditorWorldLayerVisibility,
) -> PrepareFrameArgs<'a> {
    PrepareFrameArgs {
        device: context.device(),
        queue: context.queue(),
        surface_width: SURFACE_WIDTH,
        surface_height: SURFACE_HEIGHT,
        viewport,
        camera,
        layers,
    }
}
