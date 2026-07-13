//! WC3-parity runtime game systems (epic #804): unit/player groups + selection +
//! orders (#851), save/load persistence via a game-cache/hashtable equivalent
//! (#850), point/unit special effects (#844), and cinematics (#845).
//!
//! Design doctrine:
//! * Determinism-safe presentation-vs-sim split (#804). The *sim* state -- players,
//!   unit groups, per-player selection, and issued unit orders (`groups`) plus the
//!   game cache / hashtable (`gamecache`) -- is fully order-independent (`BTreeMap`
//!   keyed, canonical iteration) and FNV-1a `state_hash`-able, so a lockstep replay
//!   or a save/load round-trip reproduces an identical hash. *Presentation* state --
//!   special effects (`effects`) and cinematics (`cinematics`) -- advances by a
//!   presentation clock and never feeds the sim hash.
//! * Fail-loud: every constructor/mutator validates and returns [`Wc3Error`] with a
//!   stable code + remediation; no silent fallbacks (#800, house error taxonomy).
//! * Faithful to the documented WC3 JASS natives (jassdoc `Blizzard.j`: gamecache
//!   value types BOOLEAN/INTEGER/REAL/UNIT/STRING, `CreateGroup`/`GroupAddUnit`/
//!   `ForGroup`, `AddSpecialEffect`/`AddSpecialEffectTarget`, cinematic mode /
//!   `TransmissionFromUnit` / cine-filter fades / camera sequences).

use litd_hash::Fnv1a64;

use crate::math::FixedVec3;

pub mod cinematics;
pub mod effects;
mod error;
pub mod gamecache;
pub mod groups;
pub mod snapshot;

pub use cinematics::{
    CameraKeyframe, CinematicRuntime, CinematicScript, FilterFade, Subtitle, Transmission,
};
pub use effects::{EffectAnchor, EffectKind, SpecialEffect, SpecialEffectRuntime};
pub use error::Wc3Error;
pub use gamecache::{CacheValue, GameCache, Hashtable};
pub use groups::{
    OrderKind, PlayerState, UnitGroup, UnitGroupRuntime, UnitGroupStats, Wc3PlayerRuntime,
};
pub use snapshot::{RuntimeSnapshot, SnapshotHeader};

/// A WC3 `player` handle. Slot index into the 0..=`MAX_PLAYERS` roster. WC3 fixes
/// this at 28 (24 users + 4 neutral); we mirror that so player-group bit math and
/// neutral-player conventions (`PLAYER_NEUTRAL_PASSIVE`) line up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlayerId(u16);

/// WC3 player-slot ceiling (0..=27): 24 controllable + 4 reserved neutral slots.
pub const MAX_PLAYERS: u16 = 28;

impl PlayerId {
    /// Construct a validated player id. Fails loud past the WC3 roster ceiling
    /// rather than silently clamping.
    pub fn new(slot: u16) -> Result<Self, Wc3Error> {
        if slot >= MAX_PLAYERS {
            return Err(Wc3Error::InvalidConfig {
                field: "player.slot".to_string(),
                reason: format!("slot {slot} is past the WC3 roster ceiling {MAX_PLAYERS}"),
            });
        }
        Ok(Self(slot))
    }

    pub const fn slot(self) -> u16 {
        self.0
    }
}

/// A stable, monotonic handle for a runtime-created object (unit group, special
/// effect, cinematic-stored handle). Mirrors WC3's opaque handle ids: never reused
/// within a run, so hashing and save/load references stay stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Wc3Handle(u64);

impl Wc3Handle {
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

// --- Deterministic FNV-1a hash primitives shared by the sim-state systems. ---

pub(crate) fn hash_u64(hasher: &mut Fnv1a64, value: u64) {
    hasher.update_u64_le(value);
}

pub(crate) fn hash_i64(hasher: &mut Fnv1a64, value: i64) {
    hasher.update_i64_le(value);
}

pub(crate) fn hash_str(hasher: &mut Fnv1a64, value: &str) {
    hash_u64(hasher, value.len() as u64);
    hasher.update(value.as_bytes());
}

pub(crate) fn hash_vec3(hasher: &mut Fnv1a64, value: FixedVec3) {
    hash_i64(hasher, value.x.raw());
    hash_i64(hasher, value.y.raw());
    hash_i64(hasher, value.z.raw());
}
