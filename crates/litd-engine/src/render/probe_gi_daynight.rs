//! Day/night baked GI states. The grid is baked once per lighting state (issues #814/#848)
//! and the runtime picks or interpolates between two frozen volumes rather than re-baking.

use crate::math::Vec3;

use super::probe_gi_query::light_level_at;
use super::probe_gi_volume::ProbeGiVolume;
use super::{ProbeGiError, luminance};

/// A discrete baked lighting state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GiTimeOfDay {
    Day,
    Night,
}

impl GiTimeOfDay {
    pub fn label(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Night => "night",
        }
    }
}

/// A set of baked probe volumes, one per lighting state, that share the same grid config.
#[derive(Debug, Clone, PartialEq)]
pub struct BakedGiStateSet {
    day: ProbeGiVolume,
    night: ProbeGiVolume,
}

impl BakedGiStateSet {
    /// Build a state set from a day and a night bake. Fails loud if the two volumes do not
    /// share the same probe lattice (they must be swappable/interpolable in place).
    pub fn new(day: ProbeGiVolume, night: ProbeGiVolume) -> Result<Self, ProbeGiError> {
        if day.config != night.config {
            return Err(ProbeGiError::InvalidConfig {
                field: "state_set".into(),
                reason: "day and night bakes must share the same probe grid config".into(),
            });
        }
        Ok(Self { day, night })
    }

    pub fn volume(&self, state: GiTimeOfDay) -> &ProbeGiVolume {
        match state {
            GiTimeOfDay::Day => &self.day,
            GiTimeOfDay::Night => &self.night,
        }
    }

    pub fn day(&self) -> &ProbeGiVolume {
        &self.day
    }

    pub fn night(&self) -> &ProbeGiVolume {
        &self.night
    }

    /// Light level at `position` in a discrete state (swap evidence: day vs night).
    pub fn light_level_in(&self, state: GiTimeOfDay, position: Vec3) -> Result<f32, ProbeGiError> {
        light_level_at(self.volume(state), position)
    }

    /// Light level at `position` blended between night (`t = 0`) and day (`t = 1`), for
    /// smooth dawn/dusk transitions without a re-bake.
    pub fn light_level_blend(&self, position: Vec3, t: f32) -> Result<f32, ProbeGiError> {
        let t = t.clamp(0.0, 1.0);
        let night = light_level_at(&self.night, position)?;
        let day = light_level_at(&self.day, position)?;
        Ok(night + (day - night) * t)
    }

    /// Irradiance at `position`/`normal` blended between night and day.
    pub fn irradiance_blend(
        &self,
        position: Vec3,
        normal: Vec3,
        t: f32,
    ) -> Result<Vec3, ProbeGiError> {
        use super::probe_gi_query::sample_irradiance;
        let t = t.clamp(0.0, 1.0);
        let night = sample_irradiance(&self.night, position, normal)?;
        let day = sample_irradiance(&self.day, position, normal)?;
        Ok(night + (day - night) * t)
    }

    /// Luminance of the blended irradiance (convenience for shading probes).
    pub fn irradiance_luminance_blend(
        &self,
        position: Vec3,
        normal: Vec3,
        t: f32,
    ) -> Result<f32, ProbeGiError> {
        Ok(luminance(self.irradiance_blend(position, normal, t)?))
    }

    /// Combined fingerprint of both baked states (frozen identity for the lowering valve).
    pub fn fingerprint(&self) -> String {
        format!(
            "day:{};night:{}",
            self.day.fingerprint(),
            self.night.fingerprint()
        )
    }
}
