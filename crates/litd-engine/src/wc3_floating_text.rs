//! WC3-parity runtime floating text / text tags (#843).
//!
//! Text tags (damage numbers, "+50 gold" labels, unit callouts) are presentation, but
//! they are advanced by integer sim ticks and positioned with fixed-point vectors so
//! their motion is bit-exact and reproducible (a replay renders identical tags). The set
//! assigns monotonic `u64` handles for a deterministic iteration order, ages every tag,
//! and reaps expired ones. Rendering ([`TextTagView`]) is a one-way projection that
//! computes the fade alpha; it never mutates sim state.

use std::collections::BTreeMap;

use litd_hash::stable_fingerprint;
use serde::{Deserialize, Serialize};

use crate::{EngineError, math::FixedVec3};

/// A single floating text tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextTag {
    pub text: String,
    pub position: FixedVec3,
    /// Per-tick velocity applied on every advance.
    pub velocity: FixedVec3,
    pub color_rgba: [u8; 4],
    pub lifetime_ticks: u32,
    pub age_ticks: u32,
    /// When true, alpha fades linearly from full to zero over the lifetime.
    pub fade: bool,
}

impl TextTag {
    /// Build a tag. `lifetime_ticks` must be > 0.
    pub fn new(
        text: impl Into<String>,
        position: FixedVec3,
        velocity: FixedVec3,
        color_rgba: [u8; 4],
        lifetime_ticks: u32,
        fade: bool,
    ) -> Result<Self, EngineError> {
        if lifetime_ticks == 0 {
            return Err(invalid("text_tag.lifetime_ticks", "must be > 0"));
        }
        Ok(Self {
            text: text.into(),
            position,
            velocity,
            color_rgba,
            lifetime_ticks,
            age_ticks: 0,
            fade,
        })
    }

    pub fn expired(&self) -> bool {
        self.age_ticks >= self.lifetime_ticks
    }

    /// Advance the tag by `dt` ticks: integrate position and age. Deterministic
    /// fixed-point math; a checked overflow errors rather than wrapping.
    fn advance(&mut self, dt: u32) -> Result<(), EngineError> {
        if dt == 0 {
            return Ok(());
        }
        let step = self
            .velocity
            .checked_mul_scalar(crate::math::Fixed::from_i32(dt as i32))?;
        self.position = self.position.checked_add(step)?;
        self.age_ticks = self.age_ticks.saturating_add(dt).min(self.lifetime_ticks);
        Ok(())
    }

    /// Current fade alpha (0..=255). Full alpha when `fade` is off.
    pub fn alpha(&self) -> u8 {
        if !self.fade {
            return self.color_rgba[3];
        }
        let remaining = self.lifetime_ticks.saturating_sub(self.age_ticks);
        let base = u32::from(self.color_rgba[3]);
        ((base * remaining) / self.lifetime_ticks.max(1)) as u8
    }
}

/// The live set of floating text tags with monotonic handles.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextTagSet {
    pub tags: BTreeMap<u64, TextTag>,
    pub next_handle: u64,
}

impl TextTagSet {
    pub fn new() -> Self {
        Self::default()
    }

    /// Spawn a tag, returning its handle.
    pub fn spawn(&mut self, tag: TextTag) -> u64 {
        let handle = self.next_handle;
        self.next_handle += 1;
        self.tags.insert(handle, tag);
        handle
    }

    pub fn get(&self, handle: u64) -> Option<&TextTag> {
        self.tags.get(&handle)
    }

    pub fn active_count(&self) -> usize {
        self.tags.len()
    }

    /// Advance every tag by `dt` ticks and reap the expired ones. Returns the
    /// handles that were removed, in ascending (deterministic) order.
    pub fn advance(&mut self, dt: u32) -> Result<Vec<u64>, EngineError> {
        for tag in self.tags.values_mut() {
            tag.advance(dt)?;
        }
        let expired: Vec<u64> = self
            .tags
            .iter()
            .filter(|(_, tag)| tag.expired())
            .map(|(handle, _)| *handle)
            .collect();
        for handle in &expired {
            self.tags.remove(handle);
        }
        Ok(expired)
    }

    /// One-way render projection of all live tags, in handle order.
    pub fn render(&self) -> Vec<TextTagView> {
        self.tags
            .iter()
            .map(|(handle, tag)| TextTagView {
                handle: *handle,
                text: tag.text.clone(),
                position: tag.position,
                alpha: tag.alpha(),
            })
            .collect()
    }

    pub fn state_fingerprint(&self) -> Result<String, EngineError> {
        stable_fingerprint(self).map_err(|error| {
            invalid(
                "state_fingerprint",
                format!("failed to fingerprint tag set: {error}"),
            )
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextTagView {
    pub handle: u64,
    pub text: String,
    pub position: FixedVec3,
    pub alpha: u8,
}

fn invalid(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::GamePackageInvalidConfig {
        field: format!("wc3.floating_text.{}", field.into()),
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "wc3_floating_text_tests.rs"]
mod wc3_floating_text_tests;
