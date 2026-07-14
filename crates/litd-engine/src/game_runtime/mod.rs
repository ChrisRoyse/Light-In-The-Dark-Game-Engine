//! Base-building & economy runtime (#1785 / #837).
//!
//! The Rust-era rebuild of the Go-era harvest/production sim (#300/#302), which was dropped
//! with g3n (#1071). Everything here is generic host machinery (#1312/#1783): resource costs,
//! harvest yields, upkeep tiers, and build times are all editor-authored data lowered into a
//! fingerprinted ruleset ([`lowered::LoweredEconomyRuleset`]) -- the engine executes the data
//! and hardcodes no game rule. All sim-affecting state is integer/fixed-point and folded into
//! a single deterministic [`world::EconomyWorld::state_hash`], so identical order streams
//! reproduce identical hashes for LAN lockstep (#85).

pub mod economy;
pub mod harvest;
pub mod lowered;
pub mod orders;
pub mod structures;
pub mod world;

pub use economy::{PlayerAccounts, apply_upkeep_multiplier, upkeep_tier_for};
pub use harvest::{Worker, WorkerEvent, WorkerPhase};
pub use lowered::{
    ECONOMY_LOWERING_SCHEMA_VERSION, ECONOMY_LOWERING_VERSION, EconomyRulesetAuthor,
    LoweredEconomyRuleset, LoweredResourceKind, LoweredResourceNode, LoweredStructureType,
    LoweredUnitEconomy, LoweredUpkeepTier, validate_ruleset, verify_lowered_economy_ron,
};
pub use orders::{EconomyOrder, OrderOutcome};
pub use structures::{ProductionItem, RallyPoint, Structure, validate_footprint};
pub use world::{ECONOMY_MAX_UNITS, EconomyWorld, TickReport};

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
