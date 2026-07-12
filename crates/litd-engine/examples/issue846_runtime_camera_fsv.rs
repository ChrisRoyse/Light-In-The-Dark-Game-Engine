//! FSV for #846: runtime cameras (apply/pan/rotate/lock; top-down default,
//! first-person option) AND the load-bearing invariant that the camera is pure
//! client state that never touches the deterministic tick.
//!
//! We run a deterministic `FixedTickSim` to a known state hash, then drive the
//! `RuntimeCamera` hard (pan, zoom, rotate, switch to first-person, walk, look,
//! lock) and re-read the sim hash: it must be unchanged. We also read back that
//! the camera actually moved (view matrices changed) and exercise three edge
//! cases (lock freeze, pitch clamp, invalid config rejected).

use std::{env, fs, path::PathBuf};

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    math::{Aabb, FixedVec3, Vec2, Vec3},
    render::{
        camera::{
            CameraControlInput, CameraControlLocks, RtsCamera, RtsCameraConfig, RtsCameraState,
        },
        runtime_camera::{
            CameraMode, FirstPersonCamera, FirstPersonConfig, FirstPersonState, RuntimeCamera,
        },
    },
    sim::{FixedTickSim, SimConfig},
};

fn bounds() -> Aabb {
    Aabb::new(Vec3::new(-64.0, -8.0, -64.0), Vec3::new(64.0, 32.0, 64.0)).unwrap()
}

fn matrix_delta(a: [f32; 16], b: [f32; 16]) -> f32 {
    a.iter().zip(b.iter()).map(|(x, y)| (x - y).abs()).sum()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let path = match env::var("LITD_RUNTIME_CAMERA_FSV_STATS") {
        Ok(path) => PathBuf::from(path),
        Err(_) => begin_issue_run("issue846_runtime_camera")?
            .run_dir()
            .join("runtime-camera-fsv-stats.txt"),
    };

    // Deterministic sim to a baseline hash.
    let mut sim = FixedTickSim::<8>::new(SimConfig::new(60)?, 0x1234_5678)?;
    sim.spawn_body(
        FixedVec3::from_i32s(1, 0, 2),
        FixedVec3::from_i32s(1, 0, 0),
        FixedVec3::ZERO,
    )?;
    sim.spawn_body(
        FixedVec3::from_i32s(-3, 0, 4),
        FixedVec3::ZERO,
        FixedVec3::from_i32s(0, 0, 1),
    )?;
    sim.run_ticks(120)?;
    let hash_before = sim.state_hash();

    // Build the runtime camera (top-down default) + first-person option.
    let mut camera = RuntimeCamera::new(
        RtsCamera::new(
            RtsCameraConfig::standard(1920, 1080, bounds()),
            RtsCameraState::isometric(Vec3::ZERO),
        )?,
        FirstPersonCamera::new(
            FirstPersonConfig::standard(1920, 1080, bounds()),
            FirstPersonState {
                position: Vec3::new(0.0, 2.0, 0.0),
                yaw_rad: 0.0,
                pitch_rad: 0.0,
            },
        )?,
    );
    let default_mode = camera.mode();
    let top_down_vp = camera.view_projection_matrix().to_cols_array();

    // Drive top-down: pan + zoom + rotate.
    camera.apply_input(
        CameraControlInput {
            pan_axis: Vec2::new(0.6, -0.4),
            zoom_axis: 0.5,
            rotate_axis: 0.3,
            pitch_axis: 0.0,
        },
        0.5,
    )?;
    let top_down_moved_vp = camera.view_projection_matrix().to_cols_array();
    let top_down_view_changed = matrix_delta(top_down_vp, top_down_moved_vp) > 1e-3;

    // Switch to first-person and drive it.
    camera.set_mode(CameraMode::FirstPerson);
    let fp_mode = camera.mode();
    let fp_vp_start = camera.view_projection_matrix().to_cols_array();
    for _ in 0..10 {
        camera.apply_input(
            CameraControlInput {
                pan_axis: Vec2::new(0.0, 1.0),
                zoom_axis: 0.0,
                rotate_axis: 0.2,
                pitch_axis: -0.1,
            },
            0.1,
        )?;
    }
    let fp_vp_end = camera.view_projection_matrix().to_cols_array();
    let fp_view_changed = matrix_delta(fp_vp_start, fp_vp_end) > 1e-3;

    // Camera must NOT have touched the sim.
    let hash_after = sim.state_hash();
    let sim_untouched = hash_before == hash_after;

    // Edge: locks freeze the first-person controller.
    camera.set_locks(CameraControlLocks {
        pan: true,
        zoom: true,
        rotate: true,
    });
    let locked_before = camera.view_projection_matrix().to_cols_array();
    camera.apply_input(
        CameraControlInput {
            pan_axis: Vec2::new(1.0, 1.0),
            zoom_axis: 1.0,
            rotate_axis: 1.0,
            pitch_axis: 1.0,
        },
        1.0,
    )?;
    let locked_after = camera.view_projection_matrix().to_cols_array();
    let locks_freeze = matrix_delta(locked_before, locked_after) < 1e-6;

    // Edge: first-person pitch clamps below +90 degrees.
    let mut fp = FirstPersonCamera::new(
        FirstPersonConfig::standard(800, 600, bounds()),
        FirstPersonState {
            position: Vec3::ZERO,
            yaw_rad: 0.0,
            pitch_rad: 0.0,
        },
    )?;
    for _ in 0..200 {
        fp.apply_input(
            CameraControlInput {
                pitch_axis: 1.0,
                ..CameraControlInput::ZERO
            },
            1.0,
        )?;
    }
    let pitch_clamped = fp.state.pitch_rad < std::f32::consts::FRAC_PI_2;

    // Edge: invalid config rejected.
    let mut bad = FirstPersonConfig::standard(800, 600, bounds());
    bad.near = 0.0;
    let invalid_rejected = FirstPersonCamera::new(
        bad,
        FirstPersonState {
            position: Vec3::ZERO,
            yaw_rad: 0.0,
            pitch_rad: 0.0,
        },
    )
    .is_err();

    let stats = format!(
        "default_mode={default_mode:?}\n\
         sim_hash_before={hash_before:016x}\n\
         sim_hash_after={hash_after:016x}\n\
         sim_untouched_by_camera={sim_untouched}\n\
         top_down_view_changed={top_down_view_changed}\n\
         first_person_mode={fp_mode:?}\n\
         first_person_view_changed={fp_view_changed}\n\
         locks_freeze_view={locks_freeze}\n\
         first_person_pitch_clamped={pitch_clamped}\n\
         invalid_config_rejected={invalid_rejected}\n",
    );

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, &stats)?;
    let persisted = fs::read_to_string(&path)?;
    if persisted != stats {
        return Err("runtime-camera FSV stats changed after physical write".into());
    }
    for expected in [
        "default_mode=TopDown",
        "sim_untouched_by_camera=true",
        "top_down_view_changed=true",
        "first_person_mode=FirstPerson",
        "first_person_view_changed=true",
        "locks_freeze_view=true",
        "first_person_pitch_clamped=true",
        "invalid_config_rejected=true",
    ] {
        if !persisted.lines().any(|line| line.trim() == expected) {
            return Err(format!("runtime-camera FSV readback missing {expected:?}").into());
        }
    }
    println!("wrote runtime-camera FSV stats to {}", path.display());
    Ok(())
}
