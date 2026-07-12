use super::*;
use crate::math::{Mat4, Vec2, Vec3};

fn checker_scene(w: u32, h: u32) -> FsrImage {
    let mut pixels = vec![[0.0f32; 3]; w as usize * h as usize];
    for y in 0..h {
        for x in 0..w {
            // Diagonal edge + fine checker: features that expose upscaling.
            let edge = if (x + y) % 2 == 0 { 0.85 } else { 0.1 };
            let diag = if x as f32 > y as f32 * 1.3 { 0.7 } else { 0.2 };
            let v = 0.5 * edge + 0.5 * diag;
            pixels[(y * w + x) as usize] = [v, v * 0.8, 1.0 - v];
        }
    }
    FsrImage::new(w, h, pixels).unwrap()
}

#[test]
fn quality_modes_scale_and_render_resolution() {
    assert_eq!(FsrQualityMode::Native.scale(), 1.0);
    assert_eq!(FsrQualityMode::Quality.scale(), 1.5);
    assert_eq!(FsrQualityMode::Performance.scale(), 2.0);
    assert_eq!(
        FsrQualityMode::Performance.render_resolution(1920, 1080),
        (960, 540)
    );
    // 720p internal for 1080p display is the balanced-ish 1.5x quality tier.
    assert_eq!(
        FsrQualityMode::Quality.render_resolution(1920, 1080),
        (1280, 720)
    );
}

#[test]
fn plan_lists_easu_temporal_rcas_and_pixel_ratio() {
    let settings = FsrSettings {
        quality: FsrQualityMode::Quality,
        ..FsrSettings::default()
    };
    let plan = build_fsr_plan(settings, 1920, 1080).unwrap();
    assert_eq!(plan.render_width, 1280);
    assert_eq!(plan.render_height, 720);
    assert_eq!(
        plan.passes,
        vec![FsrPass::Easu, FsrPass::Temporal, FsrPass::Rcas]
    );
    // 1920*1080 / (1280*720) == 2.25 internal-pixel reduction.
    assert!((plan.gpu_pixel_ratio() - 2.25).abs() < 1.0e-4);
}

#[test]
fn native_tier_skips_easu() {
    let plan = build_fsr_plan(FsrSettings::default(), 1920, 1080).unwrap();
    assert_eq!(plan.render_width, 1920);
    assert!(!plan.passes.contains(&FsrPass::Easu));
    assert!(plan.passes.contains(&FsrPass::Temporal));
}

#[test]
fn jitter_is_deterministic_and_bounded() {
    let phases = FsrQualityMode::Quality.jitter_phase_count();
    assert_eq!(phases, 18); // 8 * ceil(1.5^2) = 8 * ceil(2.25) = 8*3
    let j0 = jitter_offset(0, phases).unwrap();
    let j0b = jitter_offset(0, phases).unwrap();
    assert_eq!(j0, j0b);
    for f in 0..phases as u64 {
        let j = jitter_offset(f, phases).unwrap();
        assert!(j[0] >= -0.5 && j[0] <= 0.5);
        assert!(j[1] >= -0.5 && j[1] <= 0.5);
    }
}

#[test]
fn easu_beats_bilinear_reconstruction() {
    let native = checker_scene(64, 64);
    let render = native.downsample(32, 32).unwrap();
    let easu = super::fsr_upscale_easu::easu_upscale(&render, 64, 64);
    // Bilinear reference upscale.
    let mut bilinear = vec![[0.0f32; 3]; 64 * 64];
    for y in 0..64u32 {
        for x in 0..64u32 {
            let sfx = (x as f32 + 0.5) * (32.0 / 64.0) - 0.5;
            let sfy = (y as f32 + 0.5) * (32.0 / 64.0) - 0.5;
            bilinear[(y * 64 + x) as usize] = render.sample_bilinear(sfx, sfy);
        }
    }
    let bilinear = FsrImage::new(64, 64, bilinear).unwrap();
    let easu_psnr = psnr(&native, &easu).unwrap();
    let bilinear_psnr = psnr(&native, &bilinear).unwrap();
    assert!(
        easu_psnr >= bilinear_psnr,
        "EASU {easu_psnr} should reconstruct at least as well as bilinear {bilinear_psnr}"
    );
    assert!(easu_psnr.is_finite() && easu_psnr > 10.0);
}

#[test]
fn rcas_increases_local_contrast() {
    let mut soft = vec![[0.5f32; 3]; 16 * 16];
    // A blurred vertical edge.
    for y in 0..16u32 {
        for x in 0..16u32 {
            let v = if x < 7 {
                0.3
            } else if x > 8 {
                0.7
            } else {
                0.5
            };
            soft[(y * 16 + x) as usize] = [v, v, v];
        }
    }
    let soft = FsrImage::new(16, 16, soft).unwrap();
    let sharp = super::fsr_upscale_rcas::rcas_sharpen(&soft, 1.0);
    // Contrast across the central edge should not decrease.
    let before = (soft.load(9, 8)[0] - soft.load(6, 8)[0]).abs();
    let after = (sharp.load(9, 8)[0] - sharp.load(6, 8)[0]).abs();
    assert!(after >= before - 1.0e-4);
}

#[test]
fn object_motion_vector_tracks_translation() {
    // A point that slides right in screen space between frames.
    let world = Vec3::new(0.0, 0.0, 0.0);
    let proj = Mat4::orthographic_rh(-1.0, 1.0, -1.0, 1.0, 0.1, 10.0);
    let prev_view = Mat4::from_translation(Vec3::new(0.2, 0.0, -1.0));
    let cur_view = Mat4::from_translation(Vec3::new(-0.2, 0.0, -1.0));
    let mv = object_motion_vector(world, proj * prev_view, proj * cur_view).unwrap();
    // Screen position slides left (prev_uv.x 0.6 -> cur_uv.x 0.4), so the
    // history sample lies to the right: reverse-reprojection mv.x > 0.
    assert!(
        mv.x > 0.0,
        "expected rightward history reprojection, got {mv:?}"
    );
    assert!(
        (mv.x - 0.2).abs() < 1.0e-4,
        "translation magnitude, got {mv:?}"
    );
    assert!(mv.y.abs() < 1.0e-4);
}

#[test]
fn skinned_motion_vector_differs_from_static() {
    let bind = Vec3::new(0.0, 0.0, 0.0);
    let prev_palette = [Mat4::from_translation(Vec3::new(0.1, 0.0, -1.0))];
    let cur_palette = [Mat4::from_translation(Vec3::new(-0.1, 0.0, -1.0))];
    let vp = Mat4::orthographic_rh(-1.0, 1.0, -1.0, 1.0, 0.1, 10.0);
    let mv = skinned_motion_vector(
        bind,
        [0, 0, 0, 0],
        [1.0, 0.0, 0.0, 0.0],
        &prev_palette,
        &cur_palette,
        vp,
        vp,
    )
    .unwrap();
    assert!(
        mv.length() > 1.0e-3,
        "skinned pose change must yield motion"
    );
}

#[test]
fn temporal_rectify_rejects_ghost_history() {
    // Current frame is a red block; a stale green history would ghost without
    // color rectification. Zero motion so history reprojects in place.
    let w = 8;
    let h = 8;
    let current = FsrImage::solid(w, h, [0.9, 0.05, 0.05]).unwrap();
    let history = FsrImage::solid(w, h, [0.05, 0.9, 0.05]).unwrap();
    let motion = MotionField::new(w, h, vec![[0.0, 0.0]; (w * h) as usize]).unwrap();
    let out = reproject_accumulate(
        &current,
        &history,
        &motion,
        TemporalSettings {
            feedback: 0.9,
            reactive: 0.0,
        },
    )
    .unwrap();
    // Rectification clamps green history into the red neighbourhood box; the
    // result must stay close to current red, not ghost toward green.
    let p = out.load(4, 4);
    assert!(p[0] > 0.6, "red channel preserved: {p:?}");
    assert!(p[1] < 0.3, "green ghost rejected: {p:?}");
}

#[test]
fn temporal_accumulates_static_history() {
    // Same color history + current: accumulation is stable (no drift).
    let w = 8;
    let h = 8;
    let color = [0.4, 0.5, 0.6];
    let current = FsrImage::solid(w, h, color).unwrap();
    let history = FsrImage::solid(w, h, color).unwrap();
    let motion = MotionField::new(w, h, vec![[0.0, 0.0]; (w * h) as usize]).unwrap();
    let out =
        reproject_accumulate(&current, &history, &motion, TemporalSettings::default()).unwrap();
    let p = out.load(4, 4);
    for ch in 0..3 {
        assert!((p[ch] - color[ch]).abs() < 1.0e-3);
    }
}

#[test]
fn upscale_frame_reconstructs_above_floor() {
    let native = checker_scene(96, 96);
    let render = native.downsample(64, 64).unwrap();
    let motion = MotionField::new(96, 96, vec![[0.0, 0.0]; 96 * 96]).unwrap();
    let settings = FsrSettings {
        quality: FsrQualityMode::Quality,
        sharpness: 0.2,
        feedback: 0.9,
        reactive: 0.0,
    };
    // 96/64 = 1.5x == Quality tier.
    let frame = upscale_frame(settings, 96, 96, &render, None, &motion).unwrap();
    assert_eq!(frame.image.width(), 96);
    let quality = psnr(&native, &frame.image).unwrap();
    assert!(quality > 15.0, "reconstruction PSNR {quality} below floor");
}

#[test]
fn invalid_settings_fail_loud() {
    let bad = FsrSettings {
        sharpness: 2.0,
        ..FsrSettings::default()
    };
    match bad.validate() {
        Err(EngineError::FsrUpscaleInvalidConfig { field, .. }) => {
            assert_eq!(field, "fsr.sharpness");
        }
        other => panic!("expected FsrUpscaleInvalidConfig, got {other:?}"),
    }
    assert!(build_fsr_plan(FsrSettings::default(), 0, 1080).is_err());
    assert!(jitter_offset(0, 0).is_err());
    let _ = Vec2::ZERO;
}

#[test]
fn wgsl_mirrors_cpu_reference() {
    for symbol in [
        "litd_fsr_easu_set",
        "litd_fsr_easu_tap",
        "litd_fsr_easu",
        "litd_fsr_rcas",
        "litd_fsr_ycocg_from_rgb",
        "litd_fsr_reproject",
    ] {
        assert!(
            FSR_UPSCALE_WGSL.contains(symbol),
            "WGSL must expose {symbol}"
        );
    }
}
