use litd_engine::{
    EngineError,
    math::{Aabb, Vec2, Vec3},
};

use super::{invalid_shell, shell_state::WorldViewCameraState};

pub const ED11_BIRD_EYE_CAMERA_PROFILE_ID: &str = "ed11_bird_eye_world_authoring_v2";

const MIN_DISTANCE: f32 = 28.0;
const MAX_DISTANCE: f32 = 320.0;
const MIN_PITCH_DEGREES: f32 = -72.0;
const MAX_PITCH_DEGREES: f32 = -34.0;
const ZOOM_UNITS_PER_SCROLL_PIXEL: f32 = 0.08;
const ORBIT_DEGREES_PER_PIXEL: f32 = 0.10;
const PITCH_DEGREES_PER_PIXEL: f32 = 0.08;
const PAN_WORLD_UNITS_PER_DISTANCE: f32 = 1.0 / 780.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldViewCameraControlInput {
    pub pan_delta_px: Vec2,
    pub orbit_delta_px: Vec2,
    pub zoom_delta_px: f32,
}

impl WorldViewCameraControlInput {
    pub const ZERO: Self = Self {
        pan_delta_px: Vec2::ZERO,
        orbit_delta_px: Vec2::ZERO,
        zoom_delta_px: 0.0,
    };

    pub fn validate(self) -> Result<(), EngineError> {
        if !self.pan_delta_px.is_finite()
            || !self.orbit_delta_px.is_finite()
            || !self.zoom_delta_px.is_finite()
        {
            return invalid_shell("camera.input", "pan, orbit, and zoom deltas must be finite");
        }
        Ok(())
    }

    pub fn has_motion(self) -> bool {
        self.pan_delta_px != Vec2::ZERO
            || self.orbit_delta_px != Vec2::ZERO
            || self.zoom_delta_px != 0.0
    }
}

pub fn ed11_bird_eye_default_camera() -> WorldViewCameraState {
    WorldViewCameraState {
        target_world: Vec3::new(0.0, 0.0, -20.0),
        distance: 168.0,
        yaw_degrees: 45.0,
        pitch_degrees: -60.0,
    }
}

pub fn previous_schema_eight_stock_camera() -> WorldViewCameraState {
    WorldViewCameraState {
        target_world: Vec3::new(0.0, 0.0, -22.0),
        distance: 165.0,
        yaw_degrees: 38.0,
        pitch_degrees: -44.0,
    }
}

pub fn apply_world_view_camera_control(
    camera: WorldViewCameraState,
    world_bounds: Aabb,
    input: WorldViewCameraControlInput,
) -> Result<WorldViewCameraState, EngineError> {
    input.validate()?;
    let mut next = clamp_world_view_camera_to_profile(camera, world_bounds)?;
    if input.pan_delta_px != Vec2::ZERO {
        let yaw = next.yaw_degrees.to_radians();
        let right = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
        let forward = Vec3::new(yaw.sin(), 0.0, yaw.cos());
        let scale = (next.distance * PAN_WORLD_UNITS_PER_DISTANCE).max(0.01);
        next.target_world +=
            (right * -input.pan_delta_px.x + forward * input.pan_delta_px.y) * scale;
    }
    if input.orbit_delta_px != Vec2::ZERO {
        next.yaw_degrees =
            (next.yaw_degrees + input.orbit_delta_px.x * ORBIT_DEGREES_PER_PIXEL).rem_euclid(360.0);
        next.pitch_degrees -= input.orbit_delta_px.y * PITCH_DEGREES_PER_PIXEL;
    }
    if input.zoom_delta_px != 0.0 {
        next.distance -= input.zoom_delta_px * ZOOM_UNITS_PER_SCROLL_PIXEL;
    }
    clamp_world_view_camera_to_profile(next, world_bounds)
}

pub fn set_world_view_camera_target_xz(
    camera: WorldViewCameraState,
    world_bounds: Aabb,
    target_xz: [f32; 2],
) -> Result<WorldViewCameraState, EngineError> {
    if !target_xz[0].is_finite() || !target_xz[1].is_finite() {
        return invalid_shell("camera.target_xz", "target coordinates must be finite");
    }
    let mut next = camera;
    next.target_world.x = target_xz[0];
    next.target_world.z = target_xz[1];
    clamp_world_view_camera_to_profile(next, world_bounds)
}

pub fn clamp_world_view_camera_to_profile(
    camera: WorldViewCameraState,
    world_bounds: Aabb,
) -> Result<WorldViewCameraState, EngineError> {
    validate_world_bounds(world_bounds)?;
    validate_camera_scalars(camera)?;
    let mut next = camera;
    next.distance = next.distance.clamp(MIN_DISTANCE, MAX_DISTANCE);
    next.pitch_degrees = next
        .pitch_degrees
        .clamp(MIN_PITCH_DEGREES, MAX_PITCH_DEGREES);
    next.target_world = next.target_world.clamp(world_bounds.min, world_bounds.max);
    next.validate()?;
    Ok(next)
}

fn validate_camera_scalars(camera: WorldViewCameraState) -> Result<(), EngineError> {
    if !camera.target_world.is_finite()
        || !camera.distance.is_finite()
        || !camera.yaw_degrees.is_finite()
        || !camera.pitch_degrees.is_finite()
    {
        return invalid_shell(
            "camera",
            "camera target, distance, yaw, and pitch must be finite before profile clamping",
        );
    }
    Ok(())
}

fn validate_world_bounds(bounds: Aabb) -> Result<(), EngineError> {
    if !bounds.min.is_finite()
        || !bounds.max.is_finite()
        || bounds.min.x >= bounds.max.x
        || bounds.min.y >= bounds.max.y
        || bounds.min.z >= bounds.max.z
    {
        return invalid_shell(
            "camera.world_bounds",
            "world bounds must be finite with ordered extents",
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds() -> Aabb {
        Aabb::from_center_half_extents(Vec3::ZERO, Vec3::splat(128.0)).unwrap()
    }

    #[test]
    fn invalid_camera_control_input_fails_loud_before_mutation() {
        let before = ed11_bird_eye_default_camera();
        let input = WorldViewCameraControlInput {
            pan_delta_px: Vec2::new(f32::NAN, 0.0),
            orbit_delta_px: Vec2::ZERO,
            zoom_delta_px: 0.0,
        };

        match apply_world_view_camera_control(before, bounds(), input) {
            Err(EngineError::UiRenderInvalidConfig { field, reason }) => {
                assert_eq!(field, "editor.shell.camera.input");
                assert!(reason.contains("finite"));
            }
            other => panic!("expected camera input failure, got {other:?}"),
        }
        assert_eq!(before, ed11_bird_eye_default_camera());
        println!(
            "edge=invalid_camera_control before={:?} after={:?}",
            before,
            ed11_bird_eye_default_camera()
        );
    }

    #[test]
    fn zero_camera_control_is_explicit_no_motion() {
        let before = ed11_bird_eye_default_camera();
        let after =
            apply_world_view_camera_control(before, bounds(), WorldViewCameraControlInput::ZERO)
                .unwrap();

        assert!(!WorldViewCameraControlInput::ZERO.has_motion());
        assert_eq!(after, before);
        println!("edge=zero_camera_control before={before:?} after={after:?}");
    }
}
