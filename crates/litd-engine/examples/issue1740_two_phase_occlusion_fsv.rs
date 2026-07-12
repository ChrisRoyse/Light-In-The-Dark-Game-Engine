//! FSV for issue #1740: two-phase Hi-Z occlusion culling + multi-draw-indirect(_count),
//! GPU-driven draw path with an explicit CPU-culled non-indirect alternate path.
//!
//! Source of truth = the resolved draw set of `plan_two_phase` on a dense synthetic
//! scene (1001 instances: a near wall, 500 open objects, 500 objects hidden behind the
//! wall). We independently READ BACK:
//!
//!   1. per-phase draw counts -- proving the 500 hidden instances appear in NEITHER
//!      phase-1 nor phase-2 draws (occluded, not drawn), while newly-disoccluded open
//!      objects DO survive phase 2;
//!   2. the visible-set image hash under the GPU-indirect path == under the CPU
//!      non-indirect path == the brute-force all-visible reference (pixel-identical);
//!   3. the GPU-driven vs CPU-fallback frame-time delta.
//!
//! Three edge cases (empty scene, first frame draws everything, stale-id loud error)
//! print before/after state. Reference: Aaltonen & Haar, "GPU-Driven Rendering
//! Pipelines" (SIGGRAPH 2015); vkguide.dev compute culling; RasterGrid Hi-Z (2010).

use std::{env, fs, path::PathBuf, time::Instant};

use litd_engine::{
    EngineError,
    math::{Aabb, Vec2, Vec3},
    render::{
        batching::{BatchingSettings, Frustum, RenderInstance, ScreenRect},
        two_phase_occlusion::{DrawSubmission, TwoPhasePlan, TwoPhaseSettings, plan_two_phase},
        two_phase_raster::ColorTarget,
    },
};

const WALL_ID: u64 = 1;
const OPEN_COUNT: u64 = 500;
const HIDDEN_COUNT: u64 = 500;
const HIZ_W: u32 = 256;
const HIZ_H: u32 = 256;
const IMG_W: u32 = 256;
const IMG_H: u32 = 256;
const REPEATS: usize = 20;

fn tiny_bounds() -> Aabb {
    Aabb::from_center_half_extents(Vec3::new(0.0, 0.0, 5.0), Vec3::splat(0.4)).expect("bounds")
}

fn make_instance(id: u64, mesh: &str, rect: ScreenRect, depth: f32) -> RenderInstance {
    RenderInstance {
        id,
        mesh_id: mesh.to_string(),
        material_id: "mat".to_string(),
        world_bounds: tiny_bounds(),
        screen_rect: rect,
        nearest_depth: depth,
        index_count: 6,
    }
}

fn rect(a: f32, b: f32, c: f32, d: f32) -> ScreenRect {
    ScreenRect::new(Vec2::new(a, b), Vec2::new(c, d)).expect("valid rect")
}

/// The dense scene: id 1 = near wall covering (0.2,0.2)-(0.8,0.8) at depth 0.2;
/// ids 2..=501 = 500 open objects in the top margin (never behind the wall) at 0.5;
/// ids 502..=1001 = 500 objects tiled well INSIDE the wall at depth 0.6 (occluded).
fn dense_scene() -> Vec<RenderInstance> {
    let mut out = Vec::with_capacity(1 + OPEN_COUNT as usize + HIDDEN_COUNT as usize);
    out.push(make_instance(
        WALL_ID,
        "wall",
        rect(0.2, 0.2, 0.8, 0.8),
        0.2,
    ));

    // 500 open objects: 25 cols x 20 rows in the top band y in [0.02, 0.17].
    let (cols, rows) = (25u64, 20u64);
    let cw = 0.96 / cols as f32;
    let ch = 0.15 / rows as f32;
    for k in 0..OPEN_COUNT {
        let (gx, gy) = (k % cols, k / cols);
        let cx = 0.02 + (gx as f32 + 0.5) * cw;
        let cy = 0.02 + (gy as f32 + 0.5) * ch;
        out.push(make_instance(
            2 + k,
            "open",
            rect(cx - 0.010, cy - 0.002, cx + 0.010, cy + 0.002),
            0.5,
        ));
    }

    // 500 hidden objects: 25x20 grid confined to (0.3,0.3)-(0.7,0.7), a 0.1 margin
    // inside the wall so every footprint stays fully covered by the wall at any mip.
    let hw = 0.40 / cols as f32;
    let hh = 0.40 / rows as f32;
    for k in 0..HIDDEN_COUNT {
        let (gx, gy) = (k % cols, k / cols);
        let cx = 0.30 + (gx as f32 + 0.5) * hw;
        let cy = 0.30 + (gy as f32 + 0.5) * hh;
        out.push(make_instance(
            2 + OPEN_COUNT + k,
            "hidden",
            rect(cx - 0.004, cy - 0.004, cx + 0.004, cy + 0.004),
            0.6,
        ));
    }
    out
}

fn settings(sub: DrawSubmission) -> TwoPhaseSettings {
    TwoPhaseSettings {
        batching: BatchingSettings {
            hzb_enabled: true,
            occlusion_bias: 0.001,
            max_draw_batches: 16,
        },
        submission: sub,
        hiz_width: HIZ_W,
        hiz_height: HIZ_H,
    }
}

fn image_hash(instances: &[RenderInstance], visible: &[u64]) -> String {
    let mut target = ColorTarget::new(IMG_W, IMG_H);
    target.rasterize(instances, visible);
    target.image_hash()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let temp = litd_engine::test_temp::TestTempDir::new("issue1740-two-phase");
    let path = match env::var("LITD_ISSUE1740_STATS") {
        Ok(p) => PathBuf::from(p),
        Err(_) => temp.path().join("issue1740-two-phase-occlusion-fsv.txt"),
    };

    let instances = dense_scene();
    let total = instances.len();
    let frustum = Frustum::orthographic(Aabb::new(
        Vec3::new(-100.0, -100.0, -100.0),
        Vec3::new(100.0, 100.0, 100.0),
    )?)?;

    // Converged frame: the wall + the first 250 open objects were visible last frame.
    // The other 250 open objects are newly entering the open (must survive phase 2); the
    // 500 hidden objects are entering behind the wall (must be occluded, drawn nowhere).
    let mut previous_visible = vec![WALL_ID];
    previous_visible.extend(2..2 + 250);

    let gpu: TwoPhasePlan = plan_two_phase(
        settings(DrawSubmission::GpuIndirect),
        &frustum,
        &instances,
        &previous_visible,
    )?;
    let cpu: TwoPhasePlan = plan_two_phase(
        settings(DrawSubmission::CpuNonIndirect),
        &frustum,
        &instances,
        &previous_visible,
    )?;

    // --- Readback 1: per-phase draw counts + occluded-not-drawn proof. -----------------
    let hidden_ids: Vec<u64> = (2 + OPEN_COUNT..2 + OPEN_COUNT + HIDDEN_COUNT).collect();
    let hidden_drawn = hidden_ids
        .iter()
        .filter(|id| gpu.total_draw_ids.contains(id))
        .count();
    if hidden_drawn != 0 {
        return Err(format!(
            "{hidden_drawn} hidden (occluded) instances were drawn -- cull leaked"
        )
        .into());
    }
    if gpu.occlusion_culled_ids.len() != HIDDEN_COUNT as usize {
        return Err(format!(
            "expected {HIDDEN_COUNT} occluded instances, got {}",
            gpu.occlusion_culled_ids.len()
        )
        .into());
    }
    // phase1 = wall + 250 previously-visible open; phase2 = 250 newly-disoccluded open.
    if gpu.phase1_draw_ids.len() != 251 {
        return Err(format!(
            "phase1 expected 251 draws, got {}",
            gpu.phase1_draw_ids.len()
        )
        .into());
    }
    if gpu.phase2_draw_ids.len() != 250 {
        return Err(format!(
            "phase2 expected 250 draws, got {}",
            gpu.phase2_draw_ids.len()
        )
        .into());
    }
    if gpu.total_draw_ids.len() != 501 {
        return Err(format!("total expected 501 draws, got {}", gpu.total_draw_ids.len()).into());
    }

    // --- Readback 2: image identity across both submission paths + brute force. --------
    let gpu_hash = image_hash(&instances, &gpu.total_draw_ids);
    let cpu_hash = image_hash(&instances, &cpu.total_draw_ids);
    let brute_ids: Vec<u64> = instances.iter().map(|i| i.id).collect();
    let brute_hash = image_hash(&instances, &brute_ids);
    if gpu_hash != cpu_hash {
        return Err("GPU-indirect and CPU-non-indirect images differ".into());
    }
    if gpu_hash != brute_hash {
        return Err("two-phase-culled image differs from brute-force reference".into());
    }

    // Submission-path shape checks (explicit flag, not a silent fallback).
    if gpu.indirect_draw_count as usize != gpu.indirect_commands.len()
        || gpu.indirect_commands.is_empty()
    {
        return Err("GPU path did not fill indirect commands + count".into());
    }
    if !gpu.direct_draws.is_empty() {
        return Err("GPU path must not emit CPU direct draws".into());
    }
    if !cpu.indirect_commands.is_empty() || cpu.indirect_draw_count != 0 {
        return Err("CPU path must not emit indirect commands".into());
    }
    if cpu.direct_draws != gpu.draw_batches {
        return Err("CPU direct draws must match the resolved batches".into());
    }

    // --- Readback 3: GPU-driven vs CPU-fallback frame-time delta. ----------------------
    let gpu_ms = time_plan(
        DrawSubmission::GpuIndirect,
        &frustum,
        &instances,
        &previous_visible,
    )?;
    let cpu_ms = time_plan(
        DrawSubmission::CpuNonIndirect,
        &frustum,
        &instances,
        &previous_visible,
    )?;

    // --- Edge cases (before/after state). ---------------------------------------------
    let mut edges = Vec::new();
    // Edge A: empty scene -> no draws, no culls.
    let empty = plan_two_phase(settings(DrawSubmission::GpuIndirect), &frustum, &[], &[])?;
    edges.push(format!(
        "edgeA_empty: before instances=0 -> after total_draws={} occluded={}",
        empty.total_draw_ids.len(),
        empty.occlusion_culled_ids.len()
    ));
    if !empty.total_draw_ids.is_empty() {
        return Err("empty scene produced draws".into());
    }
    // Edge B: first frame (no previous visible) -> everything draws, nothing occluded.
    let first = plan_two_phase(
        settings(DrawSubmission::GpuIndirect),
        &frustum,
        &instances,
        &[],
    )?;
    edges.push(format!(
        "edgeB_first_frame: before previous_visible=0 -> after total_draws={} occluded={} (all {total} draw)",
        first.total_draw_ids.len(),
        first.occlusion_culled_ids.len()
    ));
    if first.total_draw_ids.len() != total || !first.occlusion_culled_ids.is_empty() {
        return Err("first frame must draw everything with zero occlusion".into());
    }
    // Edge C: stale previous id -> loud, structured error (no silent skip).
    let stale = plan_two_phase(
        settings(DrawSubmission::GpuIndirect),
        &frustum,
        &instances,
        &[999_999],
    );
    match stale {
        Err(EngineError::BatchingInvalidConfig { field, .. }) if field == "previous_visible" => {
            edges.push("edgeC_stale_id: before id=999999 -> after Err(BatchingInvalidConfig/previous_visible)".to_string());
        }
        other => return Err(format!("stale id must error loud, got {other:?}").into()),
    }

    // --- Persist + readback the stats. ------------------------------------------------
    let stats = format!(
        "issue1740 two-phase Hi-Z occlusion FSV\n\
         scene_instances={total} wall=1 open={OPEN_COUNT} hidden={HIDDEN_COUNT}\n\
         phase1_draws={} phase2_draws={} occlusion_culled={} frustum_culled={} total_draws={}\n\
         hidden_drawn={hidden_drawn} (must be 0)\n\
         image_hash_gpu={gpu_hash}\n\
         image_hash_cpu={cpu_hash}\n\
         image_hash_brute={brute_hash}\n\
         image_identical={}\n\
         indirect_draw_count={} direct_draws={}\n\
         frametime_gpu_indirect_ms={gpu_ms:.5} frametime_cpu_fallback_ms={cpu_ms:.5} delta_ms={:.5}\n\
         {}\n",
        gpu.phase1_draw_ids.len(),
        gpu.phase2_draw_ids.len(),
        gpu.occlusion_culled_ids.len(),
        gpu.frustum_culled_ids.len(),
        gpu.total_draw_ids.len(),
        gpu_hash == cpu_hash && gpu_hash == brute_hash,
        gpu.indirect_draw_count,
        cpu.direct_draws.len(),
        cpu_ms - gpu_ms,
        edges.join("\n"),
    );

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, &stats)?;
    let persisted = fs::read_to_string(&path)?;
    if persisted != stats {
        return Err("issue1740 FSV stats changed after physical write".into());
    }
    print!("{stats}");
    println!(
        "wrote issue1740 two-phase occlusion FSV stats to {}",
        path.display()
    );
    Ok(())
}

fn time_plan(
    sub: DrawSubmission,
    frustum: &Frustum,
    instances: &[RenderInstance],
    previous_visible: &[u64],
) -> Result<f64, EngineError> {
    // Warm up then measure the culling + submission-encoding cost per frame.
    let _ = plan_two_phase(settings(sub), frustum, instances, previous_visible)?;
    let t = Instant::now();
    let mut sink = 0usize;
    for _ in 0..REPEATS {
        let p = plan_two_phase(settings(sub), frustum, instances, previous_visible)?;
        sink += p.total_draw_ids.len();
    }
    std::hint::black_box(sink);
    Ok(t.elapsed().as_secs_f64() * 1e3 / REPEATS as f64)
}
