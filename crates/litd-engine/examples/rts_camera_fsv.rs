use std::{env, fs, path::PathBuf};

use litd_engine::{
    EngineError,
    math::{Aabb, Vec2, Vec3},
    render::camera::{
        CameraControlInput, CameraControlLocks, CinematicCameraPath, CinematicKeyframe, RtsCamera,
        RtsCameraConfig, RtsCameraState,
    },
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let path = env::var("LITD_RTS_CAMERA_FSV_STATS")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("tmp/issue1095-rts-camera-fsv.txt"));

    let bounds = Aabb::from_center_half_extents(Vec3::ZERO, Vec3::splat(64.0))?;
    let config = RtsCameraConfig::standard(1920, 1080, bounds);
    let mut camera = RtsCamera::new(config, RtsCameraState::isometric(Vec3::ZERO))?;
    camera.apply_input(
        CameraControlInput {
            pan_axis: Vec2::new(1.0, 0.5),
            zoom_axis: 0.5,
            rotate_axis: 0.25,
            pitch_axis: 0.0,
        },
        1.0,
    )?;

    let unlocked_distance = camera.state.distance;
    camera.locks = CameraControlLocks {
        pan: false,
        zoom: true,
        rotate: false,
    };
    camera.apply_input(
        CameraControlInput {
            zoom_axis: 1.0,
            ..CameraControlInput::ZERO
        },
        1.0,
    )?;
    let locked_distance = camera.state.distance;
    let frustum = camera.frustum()?;
    let cull_bounds = vec![
        Aabb::from_center_half_extents(camera.state.target, Vec3::splat(1.0))?,
        Aabb::from_center_half_extents(
            camera.state.target + Vec3::new(6.0, 0.0, 4.0),
            Vec3::splat(1.5),
        )?,
        Aabb::from_center_half_extents(camera.eye() - camera.forward() * 8.0, Vec3::ONE)?,
        Aabb::from_center_half_extents(Vec3::new(900.0, 0.0, 900.0), Vec3::splat(2.0))?,
    ];
    let visible = frustum.visible_indices(&cull_bounds);
    let batching_frustum = frustum.to_batching_frustum();
    let path_sample = cinematic_sample(&camera)?;
    let invalid_config_code = match invalid_config_probe() {
        Err(err @ EngineError::CameraInvalidConfig { .. }) => err.code(),
        other => panic!("expected CameraInvalidConfig, got {other:?}"),
    };

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        &path,
        format!(
            "viewport={}x{}\n\
             aspect_ratio={:.6}\n\
             target={:.3},{:.3},{:.3}\n\
             eye={:.3},{:.3},{:.3}\n\
             yaw_deg={:.3}\n\
             pitch_deg={:.3}\n\
             unlocked_distance={:.3}\n\
             locked_distance={:.3}\n\
             frustum_planes={}\n\
             batching_frustum_planes={}\n\
             visible_indices={}\n\
             visible_count={}\n\
             cinematic_target={:.3},{:.3},{:.3}\n\
             cinematic_distance={:.3}\n\
             invalid_config_code={}\n",
            camera.config.viewport_width,
            camera.config.viewport_height,
            camera.config.aspect_ratio(),
            camera.state.target.x,
            camera.state.target.y,
            camera.state.target.z,
            camera.eye().x,
            camera.eye().y,
            camera.eye().z,
            camera.state.yaw_rad.to_degrees(),
            camera.state.pitch_rad.to_degrees(),
            unlocked_distance,
            locked_distance,
            frustum.planes.len(),
            batching_frustum.planes.len(),
            visible
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(","),
            visible.len(),
            path_sample.target.x,
            path_sample.target.y,
            path_sample.target.z,
            path_sample.distance,
            invalid_config_code,
        ),
    )?;
    println!("wrote RTS camera FSV stats to {}", path.display());
    Ok(())
}

fn cinematic_sample(camera: &RtsCamera) -> Result<RtsCameraState, EngineError> {
    let path = CinematicCameraPath {
        keyframes: vec![
            CinematicKeyframe {
                time_seconds: 0.0,
                state: camera.state,
            },
            CinematicKeyframe {
                time_seconds: 2.0,
                state: RtsCameraState {
                    target: camera.state.target + Vec3::new(12.0, 0.0, 0.0),
                    distance: 48.0,
                    ..camera.state
                },
            },
        ],
    };
    path.sample(&camera.config, 1.0)
}

fn invalid_config_probe() -> Result<(), EngineError> {
    let bounds = Aabb::from_center_half_extents(Vec3::ZERO, Vec3::splat(16.0))?;
    let mut config = RtsCameraConfig::standard(1280, 720, bounds);
    config.near = 8.0;
    config.far = 4.0;
    config.validate()
}
