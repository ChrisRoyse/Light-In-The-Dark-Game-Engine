//! WC3-parity runtime day/night cycle + weather (#848).
//!
//! Time-of-day and weather are gameplay-affecting (night shrinks vision, fog/rain can
//! gate abilities), so they live in the deterministic sim as integer state advanced by
//! sim ticks -- no wall-clock, no floats. The cycle wraps at the day boundary and
//! reports how many day boundaries a step crossed (for "on every dawn" triggers).
//! Weather effects are toggled/scaled by triggers and stored in a deterministic map.

use std::collections::BTreeMap;

use litd_hash::stable_fingerprint;
use serde::{Deserialize, Serialize};

use crate::EngineError;

/// Deterministic day/night clock. `time_of_day_ticks` is always in
/// `0..day_length_ticks`. Night is `[0, dawn) union [dusk, day_length)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayNightCycle {
    pub day_length_ticks: u64,
    pub time_of_day_ticks: u64,
    pub dawn_ticks: u64,
    pub dusk_ticks: u64,
}

impl DayNightCycle {
    pub fn new(
        day_length_ticks: u64,
        dawn_ticks: u64,
        dusk_ticks: u64,
        start_ticks: u64,
    ) -> Result<Self, EngineError> {
        if day_length_ticks == 0 {
            return Err(invalid("day_night.day_length_ticks", "must be > 0"));
        }
        if !(dawn_ticks < dusk_ticks && dusk_ticks <= day_length_ticks) {
            return Err(invalid(
                "day_night.dawn_dusk",
                "require 0 <= dawn < dusk <= day_length",
            ));
        }
        if start_ticks >= day_length_ticks {
            return Err(invalid(
                "day_night.start_ticks",
                "must be < day_length_ticks",
            ));
        }
        Ok(Self {
            day_length_ticks,
            time_of_day_ticks: start_ticks,
            dawn_ticks,
            dusk_ticks,
        })
    }

    /// Advance the clock by `dt` ticks, wrapping at the day boundary. Returns the
    /// number of times midnight (the 0 boundary) was crossed -- used to fire
    /// "new day" triggers deterministically.
    pub fn advance(&mut self, dt: u64) -> u64 {
        let total = self.time_of_day_ticks + dt;
        let days_crossed = total / self.day_length_ticks;
        self.time_of_day_ticks = total % self.day_length_ticks;
        days_crossed
    }

    pub fn is_night(&self) -> bool {
        self.time_of_day_ticks < self.dawn_ticks || self.time_of_day_ticks >= self.dusk_ticks
    }

    pub fn is_day(&self) -> bool {
        !self.is_night()
    }

    /// Normalized time of day in per-mille (0..1000), integer to stay
    /// deterministic. 0 = midnight, 500 = mid-day.
    pub fn phase_permille(&self) -> u64 {
        self.time_of_day_ticks * 1000 / self.day_length_ticks
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeatherKind {
    Clear,
    Rain,
    Snow,
    Wind,
    Fog,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeatherEffect {
    pub id: String,
    pub kind: WeatherKind,
    pub region: String,
    /// Strength 0..=100.
    pub intensity_pct: u8,
    pub active: bool,
}

/// Deterministic set of weather effects keyed by id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeatherSystem {
    pub effects: BTreeMap<String, WeatherEffect>,
}

impl WeatherSystem {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_effect(
        &mut self,
        id: impl Into<String>,
        kind: WeatherKind,
        region: impl Into<String>,
        intensity_pct: u8,
    ) -> Result<(), EngineError> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(invalid("weather.id", "must be non-empty"));
        }
        if intensity_pct > 100 {
            return Err(invalid("weather.intensity_pct", "must be 0..=100"));
        }
        if self.effects.contains_key(&id) {
            return Err(invalid(
                "weather.id",
                format!("effect '{id}' already exists"),
            ));
        }
        self.effects.insert(
            id.clone(),
            WeatherEffect {
                id,
                kind,
                region: region.into(),
                intensity_pct,
                active: false,
            },
        );
        Ok(())
    }

    fn effect_mut(&mut self, id: &str) -> Result<&mut WeatherEffect, EngineError> {
        self.effects
            .get_mut(id)
            .ok_or_else(|| invalid("weather.lookup", format!("unknown weather effect '{id}'")))
    }

    pub fn set_active(&mut self, id: &str, active: bool) -> Result<(), EngineError> {
        self.effect_mut(id)?.active = active;
        Ok(())
    }

    pub fn set_intensity(&mut self, id: &str, intensity_pct: u8) -> Result<(), EngineError> {
        if intensity_pct > 100 {
            return Err(invalid("weather.intensity_pct", "must be 0..=100"));
        }
        self.effect_mut(id)?.intensity_pct = intensity_pct;
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> Result<(), EngineError> {
        self.effects
            .remove(id)
            .map(|_| ())
            .ok_or_else(|| invalid("weather.remove", format!("unknown weather effect '{id}'")))
    }

    pub fn get(&self, id: &str) -> Option<&WeatherEffect> {
        self.effects.get(id)
    }

    /// Active effects in deterministic id order.
    pub fn active_effects(&self) -> Vec<&WeatherEffect> {
        self.effects
            .values()
            .filter(|effect| effect.active)
            .collect()
    }
}

/// Aggregate runtime environment: the clock plus weather.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Environment {
    pub day_night: DayNightCycle,
    pub weather: WeatherSystem,
}

impl Environment {
    pub fn new(day_night: DayNightCycle) -> Self {
        Self {
            day_night,
            weather: WeatherSystem::new(),
        }
    }

    pub fn state_fingerprint(&self) -> Result<String, EngineError> {
        stable_fingerprint(self).map_err(|error| {
            invalid(
                "state_fingerprint",
                format!("failed to fingerprint environment: {error}"),
            )
        })
    }
}

fn invalid(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::GamePackageInvalidConfig {
        field: format!("wc3.environment.{}", field.into()),
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "wc3_environment_tests.rs"]
mod wc3_environment_tests;
