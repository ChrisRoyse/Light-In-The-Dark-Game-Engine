//! World environment authoring: global lighting + day/night cycle (#814) and
//! weather effects + global fog / visibility distance (#815).
//!
//! The environment is a first-class part of the authored [`crate::history::EditorDocument`]
//! so it persists through the same Calyx Aster world-document store and is read back as
//! source-of-truth state (no side store, per the Calyx doctrine). The day/night cycle is
//! authored as a set of hour-keyed [`LightingKeyframe`]s that a runtime samples with
//! wrap-around interpolation; [`WorldLighting::sample`] is that pure sampler.

use serde::{Deserialize, Serialize};

use litd_engine::EngineError;

const HOURS_PER_DAY: f32 = 24.0;

/// Full authored environment: lighting, weather, and fog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldEnvironment {
    pub lighting: WorldLighting,
    pub weather: WorldWeather,
    pub fog: WorldFog,
}

impl Default for WorldEnvironment {
    fn default() -> Self {
        Self {
            lighting: WorldLighting::default(),
            weather: WorldWeather::default(),
            fog: WorldFog::default(),
        }
    }
}

impl WorldEnvironment {
    pub fn validate(&self) -> Result<(), EngineError> {
        self.lighting.validate()?;
        self.weather.validate()?;
        self.fog.validate()?;
        Ok(())
    }
}

/// Global lighting + day/night cycle authoring (#814).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldLighting {
    /// Authored current time-of-day in hours, `0.0..24.0`.
    pub time_of_day_hours: f32,
    /// Whether the runtime advances `time_of_day_hours` over the cycle duration.
    pub day_night_cycle_enabled: bool,
    /// Real seconds for a full 24h cycle when enabled (must be `> 0`).
    pub cycle_duration_seconds: f32,
    /// Hour-keyed lighting keyframes, at least one, each hour in `0.0..24.0`.
    pub keyframes: Vec<LightingKeyframe>,
}

impl Default for WorldLighting {
    fn default() -> Self {
        Self {
            time_of_day_hours: 12.0,
            day_night_cycle_enabled: false,
            cycle_duration_seconds: 600.0,
            keyframes: default_day_night_keyframes(),
        }
    }
}

impl WorldLighting {
    pub fn validate(&self) -> Result<(), EngineError> {
        if !self.time_of_day_hours.is_finite()
            || self.time_of_day_hours < 0.0
            || self.time_of_day_hours >= HOURS_PER_DAY
        {
            return invalid_env(
                "lighting.time_of_day_hours",
                format!(
                    "time_of_day_hours must be in 0.0..24.0, got {}",
                    self.time_of_day_hours
                ),
            );
        }
        if !self.cycle_duration_seconds.is_finite() || self.cycle_duration_seconds <= 0.0 {
            return invalid_env(
                "lighting.cycle_duration_seconds",
                "cycle_duration_seconds must be a positive, finite value",
            );
        }
        if self.keyframes.is_empty() {
            return invalid_env(
                "lighting.keyframes",
                "at least one lighting keyframe is required",
            );
        }
        let mut previous_hour = f32::NEG_INFINITY;
        for keyframe in &self.keyframes {
            keyframe.validate()?;
            if keyframe.hour <= previous_hour {
                return invalid_env(
                    "lighting.keyframes",
                    "keyframes must be strictly ordered by ascending hour",
                );
            }
            previous_hour = keyframe.hour;
        }
        Ok(())
    }

    /// Sample the interpolated light at `hour` (wrapping into `0.0..24.0`).
    ///
    /// Interpolation is linear between the two surrounding keyframes, wrapping past
    /// midnight (the last keyframe blends into the first across the 24h boundary).
    pub fn sample(&self, hour: f32) -> Result<SampledLight, EngineError> {
        self.validate()?;
        if !hour.is_finite() {
            return invalid_env("lighting.sample", "sample hour must be finite");
        }
        let hour = hour.rem_euclid(HOURS_PER_DAY);
        let frames = &self.keyframes;
        // Single keyframe: constant lighting all day.
        if frames.len() == 1 {
            return Ok(frames[0].as_sample());
        }
        // Find the first keyframe strictly after `hour`.
        let upper_index = frames.iter().position(|frame| frame.hour > hour);
        let (lower, upper, span_start, span_end) = match upper_index {
            Some(0) => {
                // Before the first keyframe: wrap from the last keyframe across midnight.
                let last = &frames[frames.len() - 1];
                let first = &frames[0];
                (last, first, last.hour - HOURS_PER_DAY, first.hour)
            }
            Some(index) => (&frames[index - 1], &frames[index], frames[index - 1].hour, frames[index].hour),
            None => {
                // After the last keyframe: wrap from last into first across midnight.
                let last = &frames[frames.len() - 1];
                let first = &frames[0];
                (last, first, last.hour, first.hour + HOURS_PER_DAY)
            }
        };
        let span = span_end - span_start;
        let t = if span.abs() <= f32::EPSILON {
            0.0
        } else {
            ((hour - span_start) / span).clamp(0.0, 1.0)
        };
        Ok(lower.lerp(upper, t))
    }
}

/// One hour-keyed lighting keyframe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LightingKeyframe {
    pub hour: f32,
    pub sun_color: [f32; 3],
    pub sun_intensity: f32,
    pub ambient_color: [f32; 3],
    pub ambient_intensity: f32,
}

impl LightingKeyframe {
    fn validate(&self) -> Result<(), EngineError> {
        if !self.hour.is_finite() || self.hour < 0.0 || self.hour >= HOURS_PER_DAY {
            return invalid_env(
                "lighting.keyframe.hour",
                format!("keyframe hour must be in 0.0..24.0, got {}", self.hour),
            );
        }
        validate_color("lighting.keyframe.sun_color", &self.sun_color)?;
        validate_color("lighting.keyframe.ambient_color", &self.ambient_color)?;
        validate_unit("lighting.keyframe.sun_intensity", self.sun_intensity, 8.0)?;
        validate_unit(
            "lighting.keyframe.ambient_intensity",
            self.ambient_intensity,
            8.0,
        )?;
        Ok(())
    }

    fn as_sample(&self) -> SampledLight {
        SampledLight {
            hour: self.hour,
            sun_color: self.sun_color,
            sun_intensity: self.sun_intensity,
            ambient_color: self.ambient_color,
            ambient_intensity: self.ambient_intensity,
        }
    }

    fn lerp(&self, other: &LightingKeyframe, t: f32) -> SampledLight {
        SampledLight {
            hour: self.hour,
            sun_color: lerp3(self.sun_color, other.sun_color, t),
            sun_intensity: lerp1(self.sun_intensity, other.sun_intensity, t),
            ambient_color: lerp3(self.ambient_color, other.ambient_color, t),
            ambient_intensity: lerp1(self.ambient_intensity, other.ambient_intensity, t),
        }
    }
}

/// Interpolated lighting emitted by [`WorldLighting::sample`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SampledLight {
    pub hour: f32,
    pub sun_color: [f32; 3],
    pub sun_intensity: f32,
    pub ambient_color: [f32; 3],
    pub ambient_intensity: f32,
}

/// Weather effect kinds (#815).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WeatherKind {
    #[default]
    Clear,
    Rain,
    Snow,
    Sandstorm,
    Ash,
    Fog,
}

/// Global weather effect authoring (#815).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldWeather {
    pub kind: WeatherKind,
    /// Effect strength, `0.0..=1.0`.
    pub intensity: f32,
    /// Wind heading in degrees, `0.0..360.0`.
    pub wind_direction_degrees: f32,
    /// Wind speed in metres/second, `>= 0`.
    pub wind_speed: f32,
}

impl Default for WorldWeather {
    fn default() -> Self {
        Self {
            kind: WeatherKind::Clear,
            intensity: 0.0,
            wind_direction_degrees: 0.0,
            wind_speed: 0.0,
        }
    }
}

impl WorldWeather {
    pub fn validate(&self) -> Result<(), EngineError> {
        validate_unit("weather.intensity", self.intensity, 1.0)?;
        if !self.wind_direction_degrees.is_finite()
            || self.wind_direction_degrees < 0.0
            || self.wind_direction_degrees >= 360.0
        {
            return invalid_env(
                "weather.wind_direction_degrees",
                "wind_direction_degrees must be in 0.0..360.0",
            );
        }
        if !self.wind_speed.is_finite() || self.wind_speed < 0.0 || self.wind_speed > 200.0 {
            return invalid_env(
                "weather.wind_speed",
                "wind_speed must be in 0.0..=200.0 m/s",
            );
        }
        // Clear weather with a non-zero intensity is contradictory authoring.
        if self.kind == WeatherKind::Clear && self.intensity > 0.0 {
            return invalid_env(
                "weather.kind",
                "Clear weather must have intensity 0.0",
            );
        }
        Ok(())
    }
}

/// Global fog / visibility-distance authoring (#815).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldFog {
    pub enabled: bool,
    pub color: [f32; 3],
    /// Fog thickness, `0.0..=1.0`.
    pub density: f32,
    /// Distance where fog starts (metres, `>= 0`).
    pub start_distance: f32,
    /// Distance of full occlusion / visibility limit (metres, `> start_distance`).
    pub end_distance: f32,
}

impl Default for WorldFog {
    fn default() -> Self {
        Self {
            enabled: false,
            color: [0.62, 0.66, 0.72],
            density: 0.35,
            start_distance: 20.0,
            end_distance: 240.0,
        }
    }
}

impl WorldFog {
    pub fn validate(&self) -> Result<(), EngineError> {
        validate_color("fog.color", &self.color)?;
        validate_unit("fog.density", self.density, 1.0)?;
        if !self.start_distance.is_finite() || self.start_distance < 0.0 {
            return invalid_env("fog.start_distance", "start_distance must be >= 0");
        }
        if !self.end_distance.is_finite() || self.end_distance <= self.start_distance {
            return invalid_env(
                "fog.end_distance",
                "end_distance must be finite and greater than start_distance",
            );
        }
        Ok(())
    }

    /// The authored visibility distance (metres) is where fog fully occludes.
    pub fn visibility_distance(&self) -> f32 {
        self.end_distance
    }
}

fn default_day_night_keyframes() -> Vec<LightingKeyframe> {
    vec![
        LightingKeyframe {
            hour: 0.0,
            sun_color: [0.10, 0.12, 0.28],
            sun_intensity: 0.05,
            ambient_color: [0.05, 0.06, 0.16],
            ambient_intensity: 0.10,
        },
        LightingKeyframe {
            hour: 6.0,
            sun_color: [0.95, 0.66, 0.42],
            sun_intensity: 0.55,
            ambient_color: [0.35, 0.34, 0.42],
            ambient_intensity: 0.30,
        },
        LightingKeyframe {
            hour: 12.0,
            sun_color: [1.00, 0.98, 0.92],
            sun_intensity: 1.00,
            ambient_color: [0.55, 0.58, 0.66],
            ambient_intensity: 0.45,
        },
        LightingKeyframe {
            hour: 18.0,
            sun_color: [0.98, 0.52, 0.30],
            sun_intensity: 0.50,
            ambient_color: [0.32, 0.28, 0.36],
            ambient_intensity: 0.28,
        },
    ]
}

fn validate_color(field: &str, color: &[f32; 3]) -> Result<(), EngineError> {
    for channel in color {
        if !channel.is_finite() || *channel < 0.0 || *channel > 1.0 {
            return invalid_env(field, "color channels must be in 0.0..=1.0");
        }
    }
    Ok(())
}

fn validate_unit(field: &str, value: f32, max: f32) -> Result<(), EngineError> {
    if !value.is_finite() || value < 0.0 || value > max {
        return invalid_env(field, format!("value must be in 0.0..={max}, got {value}"));
    }
    Ok(())
}

fn lerp1(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [lerp1(a[0], b[0], t), lerp1(a[1], b[1], t), lerp1(a[2], b[2], t)]
}

fn invalid_env<T>(field: impl Into<String>, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(EngineError::UiRenderInvalidConfig {
        field: format!("editor.world_environment.{}", field.into()),
        reason: reason.into(),
    })
}

#[cfg(test)]
#[path = "world_environment_tests.rs"]
mod tests;
