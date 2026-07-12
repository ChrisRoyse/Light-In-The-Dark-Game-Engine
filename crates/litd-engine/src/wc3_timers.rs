//! WC3-parity runtime timers + timer windows (#841).
//!
//! Timers are deterministic: they advance by an integer number of sim ticks, never
//! wall-clock seconds, so a timer that fires on tick N fires on tick N on every
//! machine in a lockstep session (#1071). A large `advance` deterministically resolves
//! every periodic fire it crossed (no fires are dropped or coalesced). Timer *windows*
//! are presentation only: [`TimerWindowView`] is a one-way projection of timer state
//! into display strings and never feeds back into the sim.

use std::collections::BTreeMap;

use litd_hash::stable_fingerprint;
use serde::{Deserialize, Serialize};

use crate::EngineError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimerMode {
    /// Fires once when it reaches zero, then stops.
    OneShot,
    /// Fires every `period_ticks`, re-arming automatically.
    Periodic,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timer {
    pub id: String,
    pub mode: TimerMode,
    pub period_ticks: u64,
    /// Ticks until the next fire. Zero once a one-shot has expired.
    pub remaining_ticks: u64,
    /// Total number of times this timer has fired since it started.
    pub elapsed_periods: u64,
    pub paused: bool,
    pub expired: bool,
}

impl Timer {
    /// Start a timer with the given period (in ticks). `period_ticks` must be > 0.
    pub fn start(
        id: impl Into<String>,
        mode: TimerMode,
        period_ticks: u64,
    ) -> Result<Self, EngineError> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(invalid("timer.id", "must be non-empty"));
        }
        if period_ticks == 0 {
            return Err(invalid("timer.period_ticks", "must be > 0"));
        }
        Ok(Self {
            id,
            mode,
            period_ticks,
            remaining_ticks: period_ticks,
            elapsed_periods: 0,
            paused: false,
            expired: false,
        })
    }

    /// Advance this timer by `dt` ticks, returning the number of times it fired.
    /// Deterministic: for a periodic timer, a `dt` spanning multiple periods
    /// resolves every crossing.
    fn advance(&mut self, dt: u64) -> u64 {
        if self.paused || self.expired || dt == 0 {
            return 0;
        }
        let mut remaining_dt = dt;
        let mut fires = 0;
        while remaining_dt >= self.remaining_ticks {
            remaining_dt -= self.remaining_ticks;
            fires += 1;
            self.elapsed_periods += 1;
            match self.mode {
                TimerMode::OneShot => {
                    self.remaining_ticks = 0;
                    self.expired = true;
                    return fires;
                }
                TimerMode::Periodic => {
                    self.remaining_ticks = self.period_ticks;
                }
            }
        }
        self.remaining_ticks -= remaining_dt;
        fires
    }
}

/// A single timer firing during an [`TimerSet::advance`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerFired {
    pub id: String,
    pub fire_count: u64,
    pub at_tick: u64,
}

/// The set of all live timers plus the current sim tick.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerSet {
    pub timers: BTreeMap<String, Timer>,
    pub tick: u64,
}

impl TimerSet {
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or replace a timer. Returns an error if a timer with the same id
    /// already exists (WC3 timer handles are unique).
    pub fn insert(&mut self, timer: Timer) -> Result<(), EngineError> {
        if self.timers.contains_key(&timer.id) {
            return Err(invalid(
                "timer.id",
                format!("timer '{}' already exists", timer.id),
            ));
        }
        self.timers.insert(timer.id.clone(), timer);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Timer> {
        self.timers.get(id)
    }

    pub fn pause(&mut self, id: &str, paused: bool) -> Result<(), EngineError> {
        let timer = self
            .timers
            .get_mut(id)
            .ok_or_else(|| invalid("timer.pause", format!("unknown timer '{id}'")))?;
        timer.paused = paused;
        Ok(())
    }

    /// Advance the whole set by `dt` ticks. Fired events are returned in
    /// deterministic id order (BTreeMap iteration), so replay is stable.
    pub fn advance(&mut self, dt: u64) -> Vec<TimerFired> {
        self.tick += dt;
        let at_tick = self.tick;
        let mut fired = Vec::new();
        for timer in self.timers.values_mut() {
            let count = timer.advance(dt);
            if count > 0 {
                fired.push(TimerFired {
                    id: timer.id.clone(),
                    fire_count: count,
                    at_tick,
                });
            }
        }
        fired
    }

    pub fn state_fingerprint(&self) -> Result<String, EngineError> {
        stable_fingerprint(self).map_err(|error| {
            invalid(
                "state_fingerprint",
                format!("failed to fingerprint timer set: {error}"),
            )
        })
    }
}

/// Presentation-only timer window: a title bound to a timer, projected to display
/// strings. Never mutated by the sim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerWindow {
    pub id: String,
    pub timer_id: String,
    pub title: String,
}

/// One-way render projection of a [`TimerWindow`] against a [`TimerSet`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerWindowView {
    pub window_id: String,
    pub title: String,
    pub remaining_ticks: u64,
    /// `MM:SS` display of the remaining time given `ticks_per_second`.
    pub remaining_display: String,
    pub expired: bool,
}

impl TimerWindow {
    /// Project this window into a display view. Errors if the bound timer is not
    /// present or `ticks_per_second` is zero.
    pub fn render(
        &self,
        set: &TimerSet,
        ticks_per_second: u32,
    ) -> Result<TimerWindowView, EngineError> {
        if ticks_per_second == 0 {
            return Err(invalid("timer_window.ticks_per_second", "must be > 0"));
        }
        let timer = set.get(&self.timer_id).ok_or_else(|| {
            invalid(
                "timer_window.timer_id",
                format!(
                    "window '{}' references unknown timer '{}'",
                    self.id, self.timer_id
                ),
            )
        })?;
        let total_seconds = timer.remaining_ticks / u64::from(ticks_per_second);
        let minutes = total_seconds / 60;
        let seconds = total_seconds % 60;
        Ok(TimerWindowView {
            window_id: self.id.clone(),
            title: self.title.clone(),
            remaining_ticks: timer.remaining_ticks,
            remaining_display: format!("{minutes:02}:{seconds:02}"),
            expired: timer.expired,
        })
    }
}

fn invalid(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::GamePackageInvalidConfig {
        field: format!("wc3.timers.{}", field.into()),
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "wc3_timers_tests.rs"]
mod wc3_timers_tests;
