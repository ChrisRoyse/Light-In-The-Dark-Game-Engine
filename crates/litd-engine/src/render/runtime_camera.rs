//! Runtime camera modes: top-down RTS (default) and a first-class first-person
//! option, with a mode switch (#846, parent #804).
//!
//! The camera is **pure client state**: it derives view/projection matrices from
//! player input and never feeds back into the deterministic sim
//! ([`crate::sim`]). Nothing here mutates simulation state, so panning, rotating,
//! zooming, or switching modes cannot change the sim hash. The top-down mode
//! wraps the existing [`RtsCamera`]; the first-person mode is a distinct
//! controller (not a relaxed-pitch RTS hack) with its own full pitch range.

use serde::{Deserialize, Serialize};

use crate::{
    EngineError,
    math::{Aabb, Mat4, Vec3},
    render::camera::{CameraControlInput, CameraControlLocks, RtsCamera},
};

/// Which runtime camera controller is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraMode {
    /// Top-down / isometric strategy view (the default).
    TopDown,
    /// Ground-level first-person view.
    FirstPerson,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FirstPersonConfig {
    pub viewport_width: u32,
    pub viewport_height: u32,
    pub fov_y_rad: f32,
    pub near: f32,
    pub far: f32,
    /// Ground-plane movement speed (world units/second).
    pub move_speed: f32,
    /// Optional vertical fly speed (world units/second).
    pub vertical_speed: f32,
    /// Turn/look speed (radians/second).
    pub look_speed_rad: f32,
    /// Pitch clamp; unlike the RTS camera this spans looking down and up.
    pub min_pitch_rad: f32,
    pub max_pitch_rad: f32,
    pub world_bounds: Aabb,
}

impl FirstPersonConfig {
    pub fn standard(viewport_width: u32, viewport_height: u32, world_bounds: Aabb) -> Self {
        Self {
            viewport_width,
            viewport_height,
            fov_y_rad: 70.0_f32.to_radians(),
            near: 0.05,
            far: 512.0,
            move_speed: 12.0,
            vertical_speed: 8.0,
            look_speed_rad: 120.0_f32.to_radians(),
            min_pitch_rad: -85.0_f32.to_radians(),
            max_pitch_rad: 85.0_f32.to_radians(),
            world_bounds,
        }
    }

    pub fn validate(&self) -> Result<(), EngineError> {
        if self.viewport_width == 0 || self.viewport_height == 0 {
            return invalid("fp.viewport", "width and height must be non-zero");
        }
        if !self.fov_y_rad.is_finite() || !(0.1..std::f32::consts::PI).contains(&self.fov_y_rad) {
            return invalid("fp.fov_y_rad", "must be finite and inside 0.1..PI");
        }
        if !self.near.is_finite()
            || !self.far.is_finite()
            || self.near <= 0.0
            || self.near >= self.far
        {
            return invalid(
                "fp.near_far",
                "near must be finite, positive, and less than far",
            );
        }
        for (field, value) in [
            ("fp.move_speed", self.move_speed),
            ("fp.vertical_speed", self.vertical_speed),
            ("fp.look_speed_rad", self.look_speed_rad),
        ] {
            if !value.is_finite() || value < 0.0 {
                return invalid(field, "speed must be finite and non-negative");
            }
        }
        if !self.min_pitch_rad.is_finite()
            || !self.max_pitch_rad.is_finite()
            || self.min_pitch_rad >= self.max_pitch_rad
            || self.max_pitch_rad >= std::f32::consts::FRAC_PI_2
            || self.min_pitch_rad <= -std::f32::consts::FRAC_PI_2
        {
            return invalid(
                "fp.pitch",
                "pitch bounds must be finite and inside +/-90 degrees",
            );
        }
        validate_aabb("fp.world_bounds", self.world_bounds)
    }

    pub fn aspect_ratio(&self) -> f32 {
        self.viewport_width as f32 / self.viewport_height as f32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FirstPersonState {
    pub position: Vec3,
    pub yaw_rad: f32,
    pub pitch_rad: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FirstPersonCamera {
    pub config: FirstPersonConfig,
    pub state: FirstPersonState,
    pub locks: CameraControlLocks,
}

impl FirstPersonCamera {
    pub fn new(config: FirstPersonConfig, state: FirstPersonState) -> Result<Self, EngineError> {
        config.validate()?;
        let mut camera = Self {
            config,
            state,
            locks: CameraControlLocks::default(),
        };
        camera.clamp_state();
        camera.validate_state()?;
        Ok(camera)
    }

    /// Apply one input frame. `pan_axis.y` walks forward/back, `pan_axis.x`
    /// strafes, `zoom_axis` moves vertically, `rotate_axis` turns (yaw),
    /// `pitch_axis` looks up/down. Locks gate movement / vertical / look.
    pub fn apply_input(
        &mut self,
        input: CameraControlInput,
        dt_seconds: f32,
    ) -> Result<(), EngineError> {
        if !input.pan_axis.is_finite()
            || !input.zoom_axis.is_finite()
            || !input.rotate_axis.is_finite()
            || !input.pitch_axis.is_finite()
            || !dt_seconds.is_finite()
            || dt_seconds < 0.0
        {
            return invalid(
                "fp.input",
                "input axes and dt must be finite and dt non-negative",
            );
        }
        // Look first so movement uses the updated facing.
        if !self.locks.rotate {
            self.state.yaw_rad += input.rotate_axis * self.config.look_speed_rad * dt_seconds;
            self.state.pitch_rad += input.pitch_axis * self.config.look_speed_rad * dt_seconds;
        }
        if !self.locks.pan {
            // Ground-plane forward/right from yaw only (walking stays level).
            let forward = Vec3::new(self.state.yaw_rad.sin(), 0.0, self.state.yaw_rad.cos());
            let right = Vec3::new(self.state.yaw_rad.cos(), 0.0, -self.state.yaw_rad.sin());
            self.state.position += (forward * input.pan_axis.y + right * input.pan_axis.x)
                * self.config.move_speed
                * dt_seconds;
        }
        if !self.locks.zoom {
            self.state.position.y += input.zoom_axis * self.config.vertical_speed * dt_seconds;
        }
        self.clamp_state();
        self.validate_state()
    }

    pub fn eye(&self) -> Vec3 {
        self.state.position
    }

    pub fn forward(&self) -> Vec3 {
        let cos_pitch = self.state.pitch_rad.cos();
        Vec3::new(
            self.state.yaw_rad.sin() * cos_pitch,
            self.state.pitch_rad.sin(),
            self.state.yaw_rad.cos() * cos_pitch,
        )
        .normalize()
    }

    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_at_rh(self.eye(), self.eye() + self.forward(), Vec3::Y)
    }

    pub fn projection_matrix(&self) -> Mat4 {
        Mat4::perspective_rh(
            self.config.fov_y_rad,
            self.config.aspect_ratio(),
            self.config.near,
            self.config.far,
        )
    }

    pub fn view_projection_matrix(&self) -> Mat4 {
        self.projection_matrix() * self.view_matrix()
    }

    fn clamp_state(&mut self) {
        self.state.pitch_rad = self
            .state
            .pitch_rad
            .clamp(self.config.min_pitch_rad, self.config.max_pitch_rad);
        self.state.position = self
            .state
            .position
            .clamp(self.config.world_bounds.min, self.config.world_bounds.max);
    }

    fn validate_state(&self) -> Result<(), EngineError> {
        if !self.state.position.is_finite()
            || !self.state.yaw_rad.is_finite()
            || !self.state.pitch_rad.is_finite()
        {
            return invalid("fp.state", "position, yaw, and pitch must be finite");
        }
        Ok(())
    }
}

/// A runtime camera that holds both controllers and dispatches to the active one.
/// Top-down is the default mode.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RuntimeCamera {
    mode: CameraMode,
    top_down: RtsCamera,
    first_person: FirstPersonCamera,
}

impl RuntimeCamera {
    /// Construct with top-down as the default active mode.
    pub fn new(top_down: RtsCamera, first_person: FirstPersonCamera) -> Self {
        Self {
            mode: CameraMode::TopDown,
            top_down,
            first_person,
        }
    }

    pub fn mode(&self) -> CameraMode {
        self.mode
    }

    pub fn top_down(&self) -> &RtsCamera {
        &self.top_down
    }

    pub fn first_person(&self) -> &FirstPersonCamera {
        &self.first_person
    }

    /// Switch modes. Switching to first-person seeds the FP eye from the current
    /// top-down eye so the view is continuous; the yaw is carried across.
    pub fn set_mode(&mut self, mode: CameraMode) {
        if mode == self.mode {
            return;
        }
        if mode == CameraMode::FirstPerson {
            let eye = self.top_down.eye();
            self.first_person.state.position = eye.clamp(
                self.first_person.config.world_bounds.min,
                self.first_person.config.world_bounds.max,
            );
            self.first_person.state.yaw_rad = self.top_down.state.yaw_rad;
        }
        self.mode = mode;
    }

    pub fn apply_input(
        &mut self,
        input: CameraControlInput,
        dt_seconds: f32,
    ) -> Result<(), EngineError> {
        match self.mode {
            CameraMode::TopDown => self.top_down.apply_input(input, dt_seconds),
            CameraMode::FirstPerson => self.first_person.apply_input(input, dt_seconds),
        }
    }

    pub fn set_locks(&mut self, locks: CameraControlLocks) {
        self.top_down.locks = locks;
        self.first_person.locks = locks;
    }

    pub fn eye(&self) -> Vec3 {
        match self.mode {
            CameraMode::TopDown => self.top_down.eye(),
            CameraMode::FirstPerson => self.first_person.eye(),
        }
    }

    pub fn view_projection_matrix(&self) -> Mat4 {
        match self.mode {
            CameraMode::TopDown => self.top_down.view_projection_matrix(),
            CameraMode::FirstPerson => self.first_person.view_projection_matrix(),
        }
    }
}

fn validate_aabb(field: &'static str, bounds: Aabb) -> Result<(), EngineError> {
    if !bounds.min.is_finite()
        || !bounds.max.is_finite()
        || bounds.min.x > bounds.max.x
        || bounds.min.y > bounds.max.y
        || bounds.min.z > bounds.max.z
    {
        return invalid(field, "bounds must be finite with min <= max");
    }
    Ok(())
}

fn invalid<T>(field: &str, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(EngineError::CameraInvalidConfig {
        field: field.to_string(),
        reason: reason.into(),
    })
}

#[cfg(test)]
#[path = "runtime_camera_tests.rs"]
mod tests;
