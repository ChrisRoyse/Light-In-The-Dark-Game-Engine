//! WC3-parity runtime resources + upkeep (#837).
//!
//! Deterministic, integer-only resource economy that lives in the sim (it directly
//! gates gameplay: spending gold/lumber, food-cap limits, and upkeep taxation of
//! income). No floating point is used so the state is bit-exact across machines for
//! lockstep replay (`determinism_boundary`, #1071 sim/presentation split). Presentation
//! (the resource bar UI) is a one-way read of [`PlayerResources`] and is intentionally
//! not modelled here.

use std::collections::BTreeMap;

use litd_hash::stable_fingerprint;
use serde::{Deserialize, Serialize};

use crate::EngineError;

/// Built-in WarCraft-3-style resource keys. Custom resources are any other
/// non-empty ASCII key (e.g. `"favor"`, `"mana_crystal"`).
pub const GOLD: &str = "gold";
pub const LUMBER: &str = "lumber";

/// Hard ceiling on any single resource balance. Prevents `i64` overflow when
/// crediting income and keeps the deterministic state bounded.
pub const MAX_RESOURCE_BALANCE: i64 = 1_000_000_000;

/// One upkeep bracket. When a player's `food_used` is at or above `food_floor`
/// (and below the next tier's floor), income is scaled by
/// `income_numerator / income_denominator`. Mirrors WC3's No/Low/High upkeep
/// (100% / 70% / 40%) but is fully data-driven.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpkeepTier {
    pub id: String,
    pub food_floor: u32,
    pub income_numerator: u32,
    pub income_denominator: u32,
}

impl UpkeepTier {
    fn validate(&self, index: usize) -> Result<(), EngineError> {
        if self.id.trim().is_empty() {
            return Err(invalid(
                format!("upkeep_tiers[{index}].id"),
                "must be non-empty",
            ));
        }
        if self.income_denominator == 0 {
            return Err(invalid(
                format!("upkeep_tiers[{index}].income_denominator"),
                "must be non-zero",
            ));
        }
        if self.income_numerator > self.income_denominator {
            return Err(invalid(
                format!("upkeep_tiers[{index}].income_numerator"),
                "must be <= income_denominator (income is never amplified)",
            ));
        }
        Ok(())
    }

    /// Integer, truncating (floor) taxation of `base`. Deterministic: uses
    /// `i128` intermediate math to avoid overflow, then truncates.
    fn tax(&self, base: i64) -> i64 {
        let scaled = i128::from(base) * i128::from(self.income_numerator)
            / i128::from(self.income_denominator);
        scaled as i64
    }
}

/// A single player's resource wallet + food accounting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerResources {
    pub player_id: u32,
    pub balances: BTreeMap<String, i64>,
    pub food_used: u32,
    pub food_cap: u32,
}

impl PlayerResources {
    pub fn new(player_id: u32) -> Self {
        Self {
            player_id,
            balances: BTreeMap::new(),
            food_used: 0,
            food_cap: 0,
        }
    }

    pub fn balance(&self, kind: &str) -> i64 {
        self.balances.get(kind).copied().unwrap_or(0)
    }

    /// Add `amount` (>= 0) of `kind`, saturating at [`MAX_RESOURCE_BALANCE`].
    /// Returns the amount actually credited (may be less than requested if the
    /// cap was hit).
    pub fn credit(&mut self, kind: &str, amount: i64) -> Result<i64, EngineError> {
        let kind = validate_kind(kind)?;
        if amount < 0 {
            return Err(invalid("credit.amount", "must be >= 0"));
        }
        let current = self.balance(&kind);
        let target = (current + amount).min(MAX_RESOURCE_BALANCE);
        self.balances.insert(kind, target);
        Ok(target - current)
    }

    /// Spend `amount` (>= 0) of `kind`. Fails loudly if the balance is
    /// insufficient (no silent clamp) -- a build order that cannot afford a unit
    /// must be rejected, not partially charged.
    pub fn try_spend(&mut self, kind: &str, amount: i64) -> Result<(), EngineError> {
        let kind = validate_kind(kind)?;
        if amount < 0 {
            return Err(invalid("spend.amount", "must be >= 0"));
        }
        let current = self.balance(&kind);
        if current < amount {
            return Err(invalid(
                "spend.insufficient",
                format!(
                    "player {} has {current} {kind}, cannot spend {amount}",
                    self.player_id
                ),
            ));
        }
        self.balances.insert(kind, current - amount);
        Ok(())
    }

    /// True once `food_used` would exceed `food_cap` (WC3 rejects new units when
    /// food is capped). Purely a query -- callers decide policy.
    pub fn food_available(&self) -> u32 {
        self.food_cap.saturating_sub(self.food_used)
    }
}

/// The full multi-player resource ledger plus the shared upkeep schedule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceLedger {
    pub players: BTreeMap<u32, PlayerResources>,
    pub upkeep_tiers: Vec<UpkeepTier>,
}

impl ResourceLedger {
    /// Build a ledger from an upkeep schedule. The schedule is sorted by
    /// `food_floor`, must start at floor 0, and must have strictly increasing
    /// floors (no ambiguous overlap).
    pub fn new(mut upkeep_tiers: Vec<UpkeepTier>) -> Result<Self, EngineError> {
        if upkeep_tiers.is_empty() {
            return Err(invalid(
                "upkeep_tiers",
                "at least one tier (the floor-0 base rate) is required",
            ));
        }
        upkeep_tiers.sort_by_key(|tier| tier.food_floor);
        for (index, tier) in upkeep_tiers.iter().enumerate() {
            tier.validate(index)?;
            if index == 0 && tier.food_floor != 0 {
                return Err(invalid(
                    "upkeep_tiers[0].food_floor",
                    "the first (lowest) tier must have food_floor == 0",
                ));
            }
            if index > 0 && tier.food_floor == upkeep_tiers[index - 1].food_floor {
                return Err(invalid(
                    format!("upkeep_tiers[{index}].food_floor"),
                    "food floors must be strictly increasing (no duplicates)",
                ));
            }
        }
        Ok(Self {
            players: BTreeMap::new(),
            upkeep_tiers,
        })
    }

    pub fn player(&mut self, player_id: u32) -> &mut PlayerResources {
        self.players
            .entry(player_id)
            .or_insert_with(|| PlayerResources::new(player_id))
    }

    pub fn get(&self, player_id: u32) -> Option<&PlayerResources> {
        self.players.get(&player_id)
    }

    /// Resolve which upkeep tier applies to `food_used`: the highest tier whose
    /// `food_floor <= food_used`. The floor-0 tier guarantees a match.
    pub fn tier_for(&self, food_used: u32) -> &UpkeepTier {
        self.upkeep_tiers
            .iter()
            .rev()
            .find(|tier| tier.food_floor <= food_used)
            .unwrap_or(&self.upkeep_tiers[0])
    }

    /// Credit taxed income to a player: the player's current food determines the
    /// upkeep tier, which scales `base_amount` before crediting. Returns the
    /// net amount added to the wallet. This is the per-tick economy step.
    pub fn apply_income(
        &mut self,
        player_id: u32,
        kind: &str,
        base_amount: i64,
    ) -> Result<i64, EngineError> {
        if base_amount < 0 {
            return Err(invalid("income.base_amount", "must be >= 0"));
        }
        let food_used = self.player(player_id).food_used;
        let taxed = self.tier_for(food_used).tax(base_amount);
        self.player(player_id).credit(kind, taxed)
    }

    /// Deterministic content fingerprint of the entire ledger state. Two ledgers
    /// with equal fingerprints are bit-identical; used by FSV readback and by
    /// replay verification.
    pub fn state_fingerprint(&self) -> Result<String, EngineError> {
        stable_fingerprint(self).map_err(|error| {
            invalid(
                "state_fingerprint",
                format!("failed to fingerprint ledger: {error}"),
            )
        })
    }
}

fn validate_kind(kind: &str) -> Result<String, EngineError> {
    let trimmed = kind.trim();
    if trimmed.is_empty() {
        return Err(invalid("resource.kind", "must be non-empty"));
    }
    if !trimmed.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(invalid(
            "resource.kind",
            "must be printable ASCII (no spaces/control chars)",
        ));
    }
    Ok(trimmed.to_string())
}

fn invalid(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::GamePackageInvalidConfig {
        field: format!("wc3.resources.{}", field.into()),
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "wc3_resources_tests.rs"]
mod wc3_resources_tests;
