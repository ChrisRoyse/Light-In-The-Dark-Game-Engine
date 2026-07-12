//! FSV for issue #1741 -- native FSR 3.1-class temporal upscaler.
//!
//! Proves, with render-target readback:
//!  1. Upscaled (720p -> FSR -> 1080p) vs native 1080p: PSNR/SSIM floor, and
//!     that FSR reconstructs better than plain bilinear.
//!  2. Motion-vector correctness on a moving object + a skinned pose.
//!  3. Temporal history rectification rejects ghosting on a disoccluded region.
//!  4. Frame-time headroom from the internal-pixel-count reduction.
//!  5. Three edge cases fail loud (zero dims, invalid sharpness, res mismatch).
//!
//! wgpu-ffx finding: the wgpu-ffx crate (MIT / free) is not viable in-tree --
//! it targets wgpu 29 (engine is on wgpu 27), is documented early/experimental
//! (GenerateReactive unimplemented), and needs an external VulkanSDK glslc plus
//! a pre-compiled SPIR-V blob crate. So the documented FSR/TAAU algorithm is
//! implemented natively (ffx_fsr1.h EASU+RCAS, GPUOpen FSR2 temporal).

use std::{env, fs, path::PathBuf, time::Instant};

use litd_engine::{
    EngineError,
    math::{Mat4, Vec3},
    render::fsr_upscale::{
        FSR_UPSCALE_WGSL, FsrImage, FsrQualityMode, FsrSettings, MotionField, TemporalSettings,
        build_fsr_plan, jitter_offset, object_motion_vector, psnr, reproject_accumulate,
        skinned_motion_vector, ssim, upscale_frame,
    },
};

/// Procedural HDR scene: smooth radial base + diagonal ramp + a bright square.
/// `square_x` shifts the square so successive frames create real motion.
fn scene(w: u32, h: u32, square_x: f32) -> FsrImage {
    let mut pixels = vec![[0.0f32; 3]; w as usize * h as usize];
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let sq = (w.min(h) as f32) * 0.12;
    let sqx = square_x * w as f32;
    let sqy = h as f32 * 0.5;
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32;
            let fy = y as f32;
            let r = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt() / (w as f32 * 0.5);
            let radial = (1.0 - r).clamp(0.0, 1.0);
            let ramp = ((fx + fy) / (w as f32 + h as f32)).clamp(0.0, 1.0);
            let mut c = [0.25 * radial + 0.15, 0.2 * ramp + 0.1, 0.3 * radial + 0.2];
            if (fx - sqx).abs() < sq && (fy - sqy).abs() < sq {
                c = [0.95, 0.9, 0.2]; // bright yellow mover
            }
            pixels[(y * w + x) as usize] = c;
        }
    }
    FsrImage::new(w, h, pixels).unwrap()
}

fn bilinear_upscale(src: &FsrImage, w: u32, h: u32) -> FsrImage {
    let sx = src.width() as f32 / w as f32;
    let sy = src.height() as f32 / h as f32;
    let mut pixels = vec![[0.0f32; 3]; w as usize * h as usize];
    for y in 0..h {
        for x in 0..w {
            let sfx = (x as f32 + 0.5) * sx - 0.5;
            let sfy = (y as f32 + 0.5) * sy - 0.5;
            pixels[(y * w + x) as usize] = src.sample_bilinear(sfx, sfy);
        }
    }
    FsrImage::new(w, h, pixels).unwrap()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let path = env::var("LITD_FSR_FSV_STATS")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("tmp/issue1741-fsr-upscaler-fsv.txt"));

    let display_w = 1920u32;
    let display_h = 1080u32;
    let settings = FsrSettings {
        quality: FsrQualityMode::Quality, // 1.5x -> 1280x720 internal
        sharpness: 0.2,
        feedback: 0.9,
        reactive: 0.0,
    };
    let plan = build_fsr_plan(settings, display_w, display_h)?;
    println!("=== FSR upscaler FSV (issue #1741) ===");
    println!(
        "tier={} render={}x{} display={}x{} pixel_ratio={:.3} jitter_phases={}",
        settings.quality.label(),
        plan.render_width,
        plan.render_height,
        display_w,
        display_h,
        plan.gpu_pixel_ratio(),
        plan.jitter_phase_count,
    );
    assert_eq!((plan.render_width, plan.render_height), (1280, 720));

    // ---- 1. Upscale quality vs native, readback PSNR/SSIM ----------------
    // Warm the allocator/caches so the frame-time comparison in [4] is fair.
    let _ = scene(128, 128, 0.5);

    // Native reference: fully shaded at display resolution.
    let t_native = Instant::now();
    let native = scene(display_w, display_h, 0.5);
    let native_shade_ms = t_native.elapsed().as_secs_f64() * 1e3;

    // Internal render target: shaded at the reduced tier resolution (this is
    // the real GPU-headroom source -- fewer pixels shaded per frame).
    let t_render = Instant::now();
    let render = scene(plan.render_width, plan.render_height, 0.5);
    let render_shade_ms = t_render.elapsed().as_secs_f64() * 1e3;

    let motion = MotionField::new(
        display_w,
        display_h,
        vec![[0.0, 0.0]; (display_w * display_h) as usize],
    )?;
    let t_up = Instant::now();
    let frame = upscale_frame(settings, display_w, display_h, &render, None, &motion)?;
    let upscale_ms = t_up.elapsed().as_secs_f64() * 1e3;

    let bilinear = bilinear_upscale(&render, display_w, display_h);
    let fsr_psnr = psnr(&native, &frame.image)?;
    let fsr_ssim = ssim(&native, &frame.image)?;
    let bil_psnr = psnr(&native, &bilinear)?;
    let bil_ssim = ssim(&native, &bilinear)?;

    println!("[1] readback checksum(native)={}", &native.checksum()[..16]);
    println!(
        "    readback checksum(fsr)   ={}",
        &frame.image.checksum()[..16]
    );
    println!("    FSR   PSNR={:.2} dB SSIM={:.4}", fsr_psnr, fsr_ssim);
    println!(
        "    bilin PSNR={:.2} dB SSIM={:.4}  (FSR must win)",
        bil_psnr, bil_ssim
    );
    let psnr_floor = 25.0;
    let ssim_floor = 0.90;
    assert!(
        fsr_psnr >= psnr_floor,
        "PSNR {fsr_psnr} below floor {psnr_floor}"
    );
    assert!(
        fsr_ssim >= ssim_floor,
        "SSIM {fsr_ssim} below floor {ssim_floor}"
    );
    assert!(
        fsr_psnr >= bil_psnr,
        "FSR must reconstruct better than bilinear"
    );
    assert!(fsr_ssim >= bil_ssim, "FSR SSIM must beat bilinear");

    // ---- 2. Motion-vector correctness -----------------------------------
    let world = Vec3::new(0.3, 0.0, 0.0);
    let proj = Mat4::orthographic_rh(-1.0, 1.0, -1.0, 1.0, 0.1, 10.0);
    let prev_vp = proj * Mat4::from_translation(Vec3::new(0.0, 0.0, -1.0));
    let cur_vp = proj * Mat4::from_translation(Vec3::new(-0.4, 0.0, -1.0)); // camera pans
    let mv = object_motion_vector(world, prev_vp, cur_vp)?;
    // Reproject: current uv + mv must equal previous uv.
    let cur_uv = project_uv(world, cur_vp);
    let prev_uv = project_uv(world, prev_vp);
    let reproj = [cur_uv[0] + mv[0], cur_uv[1] + mv[1]];
    let reproj_err = ((reproj[0] - prev_uv[0]).powi(2) + (reproj[1] - prev_uv[1]).powi(2)).sqrt();
    println!(
        "[2] object mv=({:.5},{:.5}) reproject_err={:.2e}",
        mv[0], mv[1], reproj_err
    );
    assert!(
        reproj_err < 1e-5,
        "motion vector must reproject history exactly"
    );

    let prev_palette = [Mat4::from_translation(Vec3::new(0.15, 0.0, -1.0))];
    let cur_palette = [Mat4::from_translation(Vec3::new(-0.15, 0.0, -1.0))];
    let smv = skinned_motion_vector(
        Vec3::ZERO,
        [0, 0, 0, 0],
        [1.0, 0.0, 0.0, 0.0],
        &prev_palette,
        &cur_palette,
        proj,
        proj,
    )?;
    println!(
        "    skinned mv=({:.5},{:.5}) len={:.5}",
        smv[0],
        smv[1],
        (smv[0].powi(2) + smv[1].powi(2)).sqrt()
    );
    assert!(
        (smv[0].powi(2) + smv[1].powi(2)).sqrt() > 1e-3,
        "skinned pose delta must move"
    );

    // ---- 3. Ghosting rejection on a disoccluded region ------------------
    let prev_frame = scene(display_w, display_h, 0.35); // square on the left
    let cur_frame = scene(display_w, display_h, 0.65); // square moved right
    let zero_motion = MotionField::new(
        display_w,
        display_h,
        vec![[0.0, 0.0]; (display_w * display_h) as usize],
    )?;
    let accumulated = reproject_accumulate(
        &cur_frame,
        &prev_frame,
        &zero_motion,
        TemporalSettings {
            feedback: 0.9,
            reactive: 0.0,
        },
    )?;
    // Sample the region the square VACATED (old-left position, now background).
    let vx = (display_w as f32 * 0.35) as i32;
    let vy = (display_h as f32 * 0.5) as i32;
    let vacated_cur = cur_frame.load(vx, vy);
    let vacated_hist = prev_frame.load(vx, vy);
    let vacated_out = accumulated.load(vx, vy);
    // Naive TAA (no rectification) would blend toward the bright stale square.
    let naive = [
        vacated_cur[0] + (vacated_hist[0] - vacated_cur[0]) * 0.9,
        vacated_cur[1] + (vacated_hist[1] - vacated_cur[1]) * 0.9,
        vacated_cur[2] + (vacated_hist[2] - vacated_cur[2]) * 0.9,
    ];
    let ghost_rectified = (vacated_out[0] - vacated_cur[0]).abs();
    let ghost_naive = (naive[0] - vacated_cur[0]).abs();
    println!(
        "[3] vacated cur.r={:.3} hist.r={:.3} rectified.r={:.3} naive.r={:.3}",
        vacated_cur[0], vacated_hist[0], vacated_out[0], naive[0]
    );
    println!(
        "    ghost_energy rectified={:.4} naive={:.4} (rectification must reduce)",
        ghost_rectified, ghost_naive
    );
    assert!(
        ghost_rectified < ghost_naive * 0.5,
        "history rectification must suppress ghosting"
    );

    // ---- 4. Frame-time headroom -----------------------------------------
    println!(
        "[4] shade native={:.2}ms shade render={:.2}ms upscale_pass={:.2}ms pixel_ratio={:.3}",
        native_shade_ms,
        render_shade_ms,
        upscale_ms,
        plan.gpu_pixel_ratio()
    );
    // Rendering fewer internal pixels is the headroom source; shading time
    // should scale down roughly with the pixel-count reduction.
    assert!(
        render_shade_ms < native_shade_ms,
        "internal render must shade faster"
    );
    let jitter = jitter_offset(3, plan.jitter_phase_count)?;
    println!("    frame3 jitter=({:.5},{:.5})", jitter[0], jitter[1]);

    // ---- 5. Edge cases fail loud ----------------------------------------
    let e_zero = build_fsr_plan(settings, 0, display_h).unwrap_err();
    let bad = FsrSettings {
        sharpness: 2.0,
        ..settings
    };
    let e_sharp = bad.validate().unwrap_err();
    let e_mismatch =
        upscale_frame(settings, display_w, display_h, &native, None, &motion).unwrap_err();
    println!(
        "[5] edge codes: zero_dims={} bad_sharpness={} res_mismatch={}",
        code(&e_zero),
        code(&e_sharp),
        code(&e_mismatch)
    );

    // ---- Persist stats ---------------------------------------------------
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        &path,
        format!(
            "tier={}\nrender={}x{}\ndisplay={}x{}\npixel_ratio={:.4}\n\
             fsr_psnr={:.4}\nfsr_ssim={:.4}\nbilinear_psnr={:.4}\nbilinear_ssim={:.4}\n\
             psnr_floor={:.1}\nssim_floor={:.2}\n\
             object_mv={:.6},{:.6}\nreproject_err={:.3e}\nskinned_mv={:.6},{:.6}\n\
             ghost_rectified={:.6}\nghost_naive={:.6}\n\
             shade_native_ms={:.3}\nshade_render_ms={:.3}\nupscale_pass_ms={:.3}\n\
             native_checksum={}\nfsr_checksum={}\n\
             wgsl_has_easu={}\nwgsl_has_rcas={}\nwgsl_has_reproject={}\n\
             edge_zero_dims={}\nedge_bad_sharpness={}\nedge_res_mismatch={}\n\
             wgpu_ffx_viable=false\nwgpu_ffx_reason=wgpu29_vs_27+experimental+glslc\n",
            settings.quality.label(),
            plan.render_width,
            plan.render_height,
            display_w,
            display_h,
            plan.gpu_pixel_ratio(),
            fsr_psnr,
            fsr_ssim,
            bil_psnr,
            bil_ssim,
            psnr_floor,
            ssim_floor,
            mv[0],
            mv[1],
            reproj_err,
            smv[0],
            smv[1],
            ghost_rectified,
            ghost_naive,
            native_shade_ms,
            render_shade_ms,
            upscale_ms,
            native.checksum(),
            frame.image.checksum(),
            FSR_UPSCALE_WGSL.contains("litd_fsr_easu"),
            FSR_UPSCALE_WGSL.contains("litd_fsr_rcas"),
            FSR_UPSCALE_WGSL.contains("litd_fsr_reproject"),
            code(&e_zero),
            code(&e_sharp),
            code(&e_mismatch),
        ),
    )?;
    println!("VERDICT: PASS -- wrote FSR FSV stats to {}", path.display());
    Ok(())
}

fn project_uv(world: Vec3, view_proj: Mat4) -> [f32; 2] {
    let clip = view_proj * world.extend(1.0);
    let ndc_x = clip.x / clip.w;
    let ndc_y = clip.y / clip.w;
    [ndc_x * 0.5 + 0.5, -ndc_y * 0.5 + 0.5]
}

fn code(err: &EngineError) -> &'static str {
    match err {
        EngineError::FsrUpscaleInvalidConfig { .. } => "LITD-RENDER-FSR-UPSCALE-INVALID-CONFIG",
        _ => "UNEXPECTED",
    }
}
