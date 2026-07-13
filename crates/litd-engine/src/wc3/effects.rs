//! #844 -- special effects: spawn/attach effect models at world points or on
//! units, mirroring WC3 `AddSpecialEffect(model,x,y)` /
//! `AddSpecialEffectTarget(model,unit,attachPoint)` / `DestroyEffect` /
//! `BlzSetSpecialEffectScale`.
//!
//! This is *presentation* state (#804 sim/presentation split): it advances on a
//! presentation clock and never feeds the sim `state_hash`. It still exposes a
//! deterministic `presentation_digest` so an FSV harness can read the exact effect
//! set back. Timed effects auto-expire (WC3 birth/stand/death one-shots); untimed
//! effects live until `destroy_effect` (persistent attachments).

use std::collections::BTreeMap;

use litd_hash::Fnv1a64;

use super::{Wc3Error, Wc3Handle, hash_i64, hash_str, hash_u64, hash_vec3};
use crate::{math::FixedVec3, sim::SimBodyId};

/// Where an effect is attached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectAnchor {
    /// Fixed world point (`AddSpecialEffect`).
    Point(FixedVec3),
    /// Attached to a unit at a named attach point (`AddSpecialEffectTarget`).
    Unit { unit: SimBodyId, attach: String },
}

/// Lifetime class of an effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectKind {
    /// Lives until explicitly destroyed (persistent aura/attachment).
    Persistent,
    /// Auto-expires after `lifetime_ms` (one-shot birth/death animation).
    Timed { lifetime_ms: u64 },
}

/// A live special effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecialEffect {
    pub handle: Wc3Handle,
    pub model: String,
    pub anchor: EffectAnchor,
    pub kind: EffectKind,
    /// Scale in thousandths (1000 == 1.0x); integer so presentation stays exact.
    pub scale_milli: u32,
    /// Presentation-clock time (ms) the effect was created.
    pub birth_ms: u64,
}

impl SpecialEffect {
    fn expires_at(&self) -> Option<u64> {
        match self.kind {
            EffectKind::Persistent => None,
            EffectKind::Timed { lifetime_ms } => Some(self.birth_ms + lifetime_ms),
        }
    }
}

/// Registry of live special effects on a presentation clock.
#[derive(Debug, Clone, Default)]
pub struct SpecialEffectRuntime {
    effects: BTreeMap<u64, SpecialEffect>,
    next_handle: u64,
    clock_ms: u64,
    /// Cumulative count of effects that have expired (readback counter).
    expired_total: u64,
}

impl SpecialEffectRuntime {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clock_ms(&self) -> u64 {
        self.clock_ms
    }

    fn insert(
        &mut self,
        model: &str,
        anchor: EffectAnchor,
        kind: EffectKind,
    ) -> Result<Wc3Handle, Wc3Error> {
        if model.trim().is_empty() {
            return Err(Wc3Error::InvalidConfig {
                field: "effect.model".to_string(),
                reason: "effect model path must be non-empty".to_string(),
            });
        }
        if let EffectKind::Timed { lifetime_ms } = kind
            && lifetime_ms == 0
        {
            return Err(Wc3Error::InvalidConfig {
                field: "effect.lifetime_ms".to_string(),
                reason: "a timed effect needs a positive lifetime".to_string(),
            });
        }
        let handle = Wc3Handle::from_raw(self.next_handle);
        self.next_handle += 1;
        self.effects.insert(
            handle.raw(),
            SpecialEffect {
                handle,
                model: model.to_string(),
                anchor,
                kind,
                scale_milli: 1000,
                birth_ms: self.clock_ms,
            },
        );
        Ok(handle)
    }

    /// `AddSpecialEffect` (persistent, at a world point).
    pub fn add_effect_at_point(
        &mut self,
        model: &str,
        point: FixedVec3,
    ) -> Result<Wc3Handle, Wc3Error> {
        self.insert(model, EffectAnchor::Point(point), EffectKind::Persistent)
    }

    /// A one-shot timed effect at a world point (birth/death animation).
    pub fn add_timed_effect_at_point(
        &mut self,
        model: &str,
        point: FixedVec3,
        lifetime_ms: u64,
    ) -> Result<Wc3Handle, Wc3Error> {
        self.insert(
            model,
            EffectAnchor::Point(point),
            EffectKind::Timed { lifetime_ms },
        )
    }

    /// `AddSpecialEffectTarget` (attached to a unit).
    pub fn add_effect_on_unit(
        &mut self,
        model: &str,
        unit: SimBodyId,
        attach: &str,
    ) -> Result<Wc3Handle, Wc3Error> {
        if attach.trim().is_empty() {
            return Err(Wc3Error::InvalidConfig {
                field: "effect.attach".to_string(),
                reason: "attach point name must be non-empty (e.g. \"origin\", \"overhead\")"
                    .to_string(),
            });
        }
        self.insert(
            model,
            EffectAnchor::Unit {
                unit,
                attach: attach.to_string(),
            },
            EffectKind::Persistent,
        )
    }

    /// `BlzSetSpecialEffectScale`.
    pub fn set_scale(&mut self, effect: Wc3Handle, scale_milli: u32) -> Result<(), Wc3Error> {
        let e = self
            .effects
            .get_mut(&effect.raw())
            .ok_or(Wc3Error::EffectMissing {
                handle: effect.raw(),
            })?;
        if scale_milli == 0 {
            return Err(Wc3Error::InvalidConfig {
                field: "effect.scale_milli".to_string(),
                reason: "scale must be positive (1000 == 1.0x)".to_string(),
            });
        }
        e.scale_milli = scale_milli;
        Ok(())
    }

    /// `DestroyEffect`.
    pub fn destroy_effect(&mut self, effect: Wc3Handle) -> Result<(), Wc3Error> {
        self.effects
            .remove(&effect.raw())
            .map(|_| ())
            .ok_or(Wc3Error::EffectMissing {
                handle: effect.raw(),
            })
    }

    /// Advance the presentation clock, auto-expiring timed effects whose lifetime
    /// has elapsed. Returns how many expired on this step.
    pub fn advance_ms(&mut self, dt_ms: u64) -> usize {
        self.clock_ms += dt_ms;
        let now = self.clock_ms;
        let expired: Vec<u64> = self
            .effects
            .iter()
            .filter(|(_, e)| e.expires_at().is_some_and(|end| now >= end))
            .map(|(handle, _)| *handle)
            .collect();
        for handle in &expired {
            self.effects.remove(handle);
        }
        self.expired_total += expired.len() as u64;
        expired.len()
    }

    pub fn effect(&self, effect: Wc3Handle) -> Option<&SpecialEffect> {
        self.effects.get(&effect.raw())
    }

    pub fn alive_count(&self) -> usize {
        self.effects.len()
    }

    pub fn expired_total(&self) -> u64 {
        self.expired_total
    }

    /// Handles of effects currently attached to a given unit (WC3 death cleanup).
    pub fn effects_on_unit(&self, unit: SimBodyId) -> Vec<Wc3Handle> {
        self.effects
            .values()
            .filter(|e| matches!(&e.anchor, EffectAnchor::Unit { unit: u, .. } if *u == unit))
            .map(|e| e.handle)
            .collect()
    }

    /// Destroy every effect attached to a unit (call when the unit dies).
    pub fn destroy_effects_on_unit(&mut self, unit: SimBodyId) -> usize {
        let doomed: Vec<u64> = self
            .effects
            .iter()
            .filter(|(_, e)| matches!(&e.anchor, EffectAnchor::Unit { unit: u, .. } if *u == unit))
            .map(|(handle, _)| *handle)
            .collect();
        for handle in &doomed {
            self.effects.remove(handle);
        }
        doomed.len()
    }

    /// Deterministic digest of the live effect set (presentation readback only --
    /// NOT part of the sim state hash).
    pub fn presentation_digest(&self) -> u64 {
        let mut hasher = Fnv1a64::new();
        hash_u64(&mut hasher, self.clock_ms);
        hash_u64(&mut hasher, self.next_handle);
        hash_u64(&mut hasher, self.expired_total);
        hash_u64(&mut hasher, self.effects.len() as u64);
        for (handle, e) in &self.effects {
            hash_u64(&mut hasher, *handle);
            hash_str(&mut hasher, &e.model);
            hash_u64(&mut hasher, u64::from(e.scale_milli));
            hash_u64(&mut hasher, e.birth_ms);
            match &e.anchor {
                EffectAnchor::Point(p) => {
                    hash_u64(&mut hasher, 0);
                    hash_vec3(&mut hasher, *p);
                }
                EffectAnchor::Unit { unit, attach } => {
                    hash_u64(&mut hasher, 1);
                    hash_u64(&mut hasher, u64::from(unit.index()));
                    hash_str(&mut hasher, attach);
                }
            }
            match e.kind {
                EffectKind::Persistent => hash_u64(&mut hasher, 0),
                EffectKind::Timed { lifetime_ms } => {
                    hash_u64(&mut hasher, 1);
                    hash_i64(&mut hasher, lifetime_ms as i64);
                }
            }
        }
        hasher.finish()
    }
}

#[cfg(test)]
#[path = "effects_tests.rs"]
mod effects_tests;
