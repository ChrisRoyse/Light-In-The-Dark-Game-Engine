use super::*;
use crate::{
    math::Vec2,
    render::camera::{CameraControlInput, RtsCameraConfig, RtsCameraState},
};

fn bounds() -> Aabb {
    Aabb::new(Vec3::new(-64.0, -8.0, -64.0), Vec3::new(64.0, 32.0, 64.0)).unwrap()
}

fn top_down() -> RtsCamera {
    RtsCamera::new(
        RtsCameraConfig::standard(1920, 1080, bounds()),
        RtsCameraState::isometric(Vec3::ZERO),
    )
    .unwrap()
}

fn first_person() -> FirstPersonCamera {
    FirstPersonCamera::new(
        FirstPersonConfig::standard(1920, 1080, bounds()),
        FirstPersonState {
            position: Vec3::new(0.0, 2.0, 0.0),
            yaw_rad: 0.0,
            pitch_rad: 0.0,
        },
    )
    .unwrap()
}

fn runtime() -> RuntimeCamera {
    RuntimeCamera::new(top_down(), first_person())
}

fn finite_matrix(m: Mat4) -> bool {
    m.to_cols_array().iter().all(|v| v.is_finite())
}

#[test]
fn default_mode_is_top_down() {
    let cam = runtime();
    assert_eq!(cam.mode(), CameraMode::TopDown);
    assert!(finite_matrix(cam.view_projection_matrix()));
}

#[test]
fn first_person_walks_forward() {
    let mut fp = first_person();
    let before = fp.state.position;
    fp.apply_input(
        CameraControlInput {
            pan_axis: Vec2::new(0.0, 1.0),
            ..CameraControlInput::ZERO
        },
        1.0,
    )
    .unwrap();
    // yaw 0 -> forward is +Z.
    assert!(fp.state.position.z > before.z);
    assert!((fp.state.position.x - before.x).abs() < 1e-4);
}

#[test]
fn first_person_pitch_clamps() {
    let mut fp = first_person();
    // Look straight up for a long time -> clamped below +90 degrees.
    for _ in 0..100 {
        fp.apply_input(
            CameraControlInput {
                pitch_axis: 1.0,
                ..CameraControlInput::ZERO
            },
            1.0,
        )
        .unwrap();
    }
    assert!(fp.state.pitch_rad <= fp.config.max_pitch_rad + 1e-6);
    assert!(fp.forward().is_finite());
}

#[test]
fn switch_to_first_person_seeds_from_top_down_eye() {
    let mut cam = runtime();
    let td_eye = cam.top_down().eye();
    cam.set_mode(CameraMode::FirstPerson);
    assert_eq!(cam.mode(), CameraMode::FirstPerson);
    let fp_eye = cam.first_person().eye();
    // Seeded within world bounds and close to the top-down eye (clamped).
    let clamped = td_eye.clamp(bounds().min, bounds().max);
    assert!((fp_eye - clamped).length() < 1e-3);
}

#[test]
fn locks_freeze_movement_and_look() {
    let mut cam = runtime();
    cam.set_mode(CameraMode::FirstPerson);
    cam.set_locks(CameraControlLocks {
        pan: true,
        zoom: true,
        rotate: true,
    });
    let before = *cam.first_person();
    cam.apply_input(
        CameraControlInput {
            pan_axis: Vec2::new(1.0, 1.0),
            zoom_axis: 1.0,
            rotate_axis: 1.0,
            pitch_axis: 1.0,
        },
        1.0,
    )
    .unwrap();
    assert_eq!(before.state, cam.first_person().state);
}

#[test]
fn invalid_first_person_config_errors() {
    let mut cfg = FirstPersonConfig::standard(1920, 1080, bounds());
    cfg.viewport_width = 0;
    assert!(
        FirstPersonCamera::new(
            cfg,
            FirstPersonState {
                position: Vec3::ZERO,
                yaw_rad: 0.0,
                pitch_rad: 0.0,
            }
        )
        .is_err()
    );
}

#[test]
fn top_down_mode_still_pans() {
    let mut cam = runtime();
    let before = cam.top_down().state.target;
    cam.apply_input(
        CameraControlInput {
            pan_axis: Vec2::new(0.0, 1.0),
            ..CameraControlInput::ZERO
        },
        0.5,
    )
    .unwrap();
    assert_ne!(before, cam.top_down().state.target);
}
