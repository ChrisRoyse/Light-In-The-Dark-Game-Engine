//! WC3-parity match roster: players, forces (teams), and directed alliance
//! stances carrying shared vision / shared control (#836, parent #804).
//!
//! This is deterministic **match setup + relationship** state: it feeds the
//! deterministic sim (per-player fog in [`crate::match_fog`]) and the game-over
//! evaluator ([`crate::match_victory`]), so ordering is stable and every query is
//! pure. Alliance stances are stored per **directed** ordered pair `(from, to)`
//! exactly like Warcraft III: player A can grant vision to B without B granting
//! vision back. A missing stance is the enemy default (nothing shared).
//!
//! Source of truth is the in-memory [`MatchPlayers`]; [`MatchPlayers::state_digest`]
//! is the FNV-1a fingerprint used for Full-State-Verification readback.

use std::collections::BTreeMap;

use litd_hash::Fnv1a64;
use serde::{Deserialize, Serialize};

use crate::EngineError;

/// Stable identifier for a player slot (WC3 slots 0..=n).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PlayerId(pub u32);

/// Stable identifier for a force (team). Players on the same force are grouped at
/// match start; alliance stances still govern the actual relationships.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ForceId(pub u32);

/// Who drives a player slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayerController {
    Human,
    Computer,
    /// Neutral passive/hostile/victim slots (WC3 player 12+). Never wins/loses.
    Neutral,
}

/// Lifecycle status of a player within a running match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayerStatus {
    /// In the match with surviving assets.
    Active,
    /// Eliminated (all victory-relevant assets lost, or resigned).
    Defeated,
    /// Left the game (disconnect); treated as not competing.
    Left,
}

/// A single roster slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerSlot {
    pub id: PlayerId,
    pub force: ForceId,
    pub controller: PlayerController,
    pub status: PlayerStatus,
}

impl PlayerSlot {
    /// A player still competing for victory: active and not a neutral slot.
    pub fn is_competing(&self) -> bool {
        self.status == PlayerStatus::Active && self.controller != PlayerController::Neutral
    }
}

/// Directed alliance stance from a source player toward a target player. All
/// flags are one-directional: they describe what the **source** grants to the
/// **target**.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllianceStance {
    /// Source treats target as an ally (target is not an enemy of source).
    pub allied: bool,
    /// Source shares its vision with target (target sees through source's units).
    pub shared_vision: bool,
    /// Source lets target command its units.
    pub shared_control: bool,
}

impl AllianceStance {
    /// The implicit stance for any pair with no explicit entry: full enemy.
    pub const ENEMY: Self = Self {
        allied: false,
        shared_vision: false,
        shared_control: false,
    };

    /// The default team stance applied by [`MatchPlayers::apply_force_defaults`]:
    /// allied with shared vision, matching WC3's "fixed teams" preset. Shared
    /// control is opt-in and stays off.
    pub const TEAM: Self = Self {
        allied: true,
        shared_vision: true,
        shared_control: false,
    };
}

/// The deterministic match roster + directed alliance graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchPlayers {
    // BTreeMap keeps players + stances in a single deterministic order for
    // hashing/iteration regardless of insertion order.
    players: BTreeMap<u32, PlayerSlot>,
    stances: BTreeMap<(u32, u32), AllianceStance>,
}

impl Default for MatchPlayers {
    fn default() -> Self {
        Self::new()
    }
}

impl MatchPlayers {
    pub fn new() -> Self {
        Self {
            players: BTreeMap::new(),
            stances: BTreeMap::new(),
        }
    }

    /// Register a player slot. Rejects a duplicate id.
    pub fn add_player(
        &mut self,
        id: PlayerId,
        force: ForceId,
        controller: PlayerController,
    ) -> Result<(), EngineError> {
        if self.players.contains_key(&id.0) {
            return invalid(
                "player.id",
                format!("player {} is already registered", id.0),
            );
        }
        self.players.insert(
            id.0,
            PlayerSlot {
                id,
                force,
                controller,
                status: PlayerStatus::Active,
            },
        );
        Ok(())
    }

    pub fn player(&self, id: PlayerId) -> Option<PlayerSlot> {
        self.players.get(&id.0).copied()
    }

    pub fn player_count(&self) -> usize {
        self.players.len()
    }

    /// Players in ascending id order (deterministic).
    pub fn players(&self) -> impl Iterator<Item = PlayerSlot> + '_ {
        self.players.values().copied()
    }

    /// The distinct forces present, in ascending id order.
    pub fn forces(&self) -> Vec<ForceId> {
        let mut forces: Vec<ForceId> = self
            .players
            .values()
            .map(|slot| slot.force)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        forces.sort();
        forces
    }

    /// Members of a force in ascending id order.
    pub fn force_members(&self, force: ForceId) -> Vec<PlayerId> {
        self.players
            .values()
            .filter(|slot| slot.force == force)
            .map(|slot| slot.id)
            .collect()
    }

    pub fn set_status(&mut self, id: PlayerId, status: PlayerStatus) -> Result<(), EngineError> {
        let slot = self
            .players
            .get_mut(&id.0)
            .ok_or_else(|| unknown_player("status", id))?;
        slot.status = status;
        Ok(())
    }

    /// Set the directed stance from `from` toward `to`. Both players must exist
    /// and be distinct.
    pub fn set_stance(
        &mut self,
        from: PlayerId,
        to: PlayerId,
        stance: AllianceStance,
    ) -> Result<(), EngineError> {
        if from == to {
            return invalid("stance", "a player cannot set a stance toward itself");
        }
        if !self.players.contains_key(&from.0) {
            return Err(unknown_player("stance.from", from));
        }
        if !self.players.contains_key(&to.0) {
            return Err(unknown_player("stance.to", to));
        }
        self.stances.insert((from.0, to.0), stance);
        Ok(())
    }

    /// Populate [`AllianceStance::TEAM`] for every ordered same-force pair. Does
    /// not touch cross-force pairs (they stay enemies) nor overwrite an existing
    /// explicit stance.
    pub fn apply_force_defaults(&mut self) {
        let slots: Vec<PlayerSlot> = self.players.values().copied().collect();
        for a in &slots {
            for b in &slots {
                if a.id == b.id || a.force != b.force {
                    continue;
                }
                self.stances
                    .entry((a.id.0, b.id.0))
                    .or_insert(AllianceStance::TEAM);
            }
        }
    }

    /// The directed stance from `from` toward `to`; [`AllianceStance::ENEMY`] if
    /// none was set.
    pub fn stance(&self, from: PlayerId, to: PlayerId) -> AllianceStance {
        if from == to {
            // A player is trivially "allied" with itself with full sharing.
            return AllianceStance {
                allied: true,
                shared_vision: true,
                shared_control: true,
            };
        }
        self.stances
            .get(&(from.0, to.0))
            .copied()
            .unwrap_or(AllianceStance::ENEMY)
    }

    /// True only when the alliance is reciprocal (both directions allied). Enemy
    /// detection and victory grouping use mutual alliance so a one-sided
    /// declaration does not make two players teammates.
    pub fn are_mutually_allied(&self, a: PlayerId, b: PlayerId) -> bool {
        if a == b {
            return true;
        }
        self.stance(a, b).allied && self.stance(b, a).allied
    }

    /// True when `donor` shares its vision with `viewer` (directed).
    pub fn shares_vision(&self, donor: PlayerId, viewer: PlayerId) -> bool {
        donor == viewer || self.stance(donor, viewer).shared_vision
    }

    /// True when `owner` lets `commander` control its units (directed).
    pub fn shares_control(&self, owner: PlayerId, commander: PlayerId) -> bool {
        owner == commander || self.stance(owner, commander).shared_control
    }

    /// Every player whose vision `viewer` can see through, including `viewer`
    /// itself, in ascending id order. This is exactly the donor set the fog layer
    /// unions when computing `viewer`'s visible region.
    pub fn vision_donors(&self, viewer: PlayerId) -> Vec<PlayerId> {
        self.players
            .values()
            .filter(|slot| self.shares_vision(slot.id, viewer))
            .map(|slot| slot.id)
            .collect()
    }

    /// Deterministic FNV-1a fingerprint of the entire roster + alliance graph for
    /// FSV readback. Order-stable via the BTreeMaps.
    pub fn state_digest(&self) -> u64 {
        let mut hasher = Fnv1a64::new();
        hasher.update_u64_le(self.players.len() as u64);
        for slot in self.players.values() {
            hasher.update_u64_le(u64::from(slot.id.0));
            hasher.update_u64_le(u64::from(slot.force.0));
            hasher.update_u8(controller_tag(slot.controller));
            hasher.update_u8(status_tag(slot.status));
        }
        hasher.update_u64_le(self.stances.len() as u64);
        for ((from, to), stance) in &self.stances {
            hasher.update_u64_le(u64::from(*from));
            hasher.update_u64_le(u64::from(*to));
            hasher.update_u8(stance_bits(*stance));
        }
        hasher.finish()
    }
}

fn controller_tag(controller: PlayerController) -> u8 {
    match controller {
        PlayerController::Human => 0,
        PlayerController::Computer => 1,
        PlayerController::Neutral => 2,
    }
}

fn status_tag(status: PlayerStatus) -> u8 {
    match status {
        PlayerStatus::Active => 0,
        PlayerStatus::Defeated => 1,
        PlayerStatus::Left => 2,
    }
}

fn stance_bits(stance: AllianceStance) -> u8 {
    (stance.allied as u8)
        | ((stance.shared_vision as u8) << 1)
        | ((stance.shared_control as u8) << 2)
}

fn invalid<T>(field: &str, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(EngineError::MatchInvalid {
        domain: "players".to_string(),
        field: field.to_string(),
        reason: reason.into(),
    })
}

fn unknown_player(field: &str, id: PlayerId) -> EngineError {
    EngineError::MatchInvalid {
        domain: "players".to_string(),
        field: field.to_string(),
        reason: format!("player {} is not registered", id.0),
    }
}

#[cfg(test)]
#[path = "match_players_tests.rs"]
mod tests;
