//! #1843: the lowered runtime datasets a packaged `.litdgame` carries so the
//! `litd-game` host can instantiate the Wave-4 runtime systems from PACKAGE data.
//!
//! A [`RuntimeDatasetsManifest`] bundles the three fingerprinted lowered artifacts the
//! runtime consumes -- the economy ruleset ([`LoweredEconomyRuleset`], #1785/#837), the
//! match blueprint ([`LoweredMatch`], #804/#836/#838), and the runtime tuning constants
//! ([`LoweredRuntimeConstants`], lowered from #827 gameplay constants + #848 day/night).
//! It is embedded in the runtime package envelope (`game_package.rs`) exactly like the
//! #853 campaign manifest, and is validated FAIL-LOUD at package load: a corrupt or
//! sabotaged sub-dataset changes its own fingerprint, which changes the manifest
//! fingerprint, so [`validate_runtime_datasets`] rejects it with a typed error rather
//! than booting a tampered match.
//!
//! The datasets are LOWERED (produced by the editor object-data lowering valve from the
//! real authored records), never authored in Rust: the runtime executes the numbers and
//! hardcodes no rule (#1312/#1783).

use serde::{Deserialize, Serialize};

use crate::EngineError;

use super::blueprint::LoweredMatch;
use super::lowered::{LoweredEconomyRuleset, validate_ruleset, verify_lowered_economy_ron};
use super::time_of_day::TimeOfDayConfig;

pub const LITD_RUNTIME_DATASETS_SCHEMA: &str = "litd.game.runtime_datasets.v1";
pub const LITD_RUNTIME_CONSTANTS_SCHEMA: &str = "litd.game.runtime_constants.v1";

fn datasets_error<T>(field: &str, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(EngineError::GamePackageInvalidConfig {
        field: format!("litd_game.package.runtime_datasets.{field}"),
        reason: reason.into(),
    })
}

/// The runtime tuning the host needs beyond the economy ruleset: the day/night cycle
/// and sight config (#848), the fog grid geometry (#847), the per-unit base vision, and
/// the deterministic match seed. Every field is integer -- lowered from the #827
/// gameplay-constants record, never hardcoded. Self-fingerprinted so a mutated field
/// is detected on load.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoweredRuntimeConstants {
    pub schema: String,
    /// Ticks per second the whole runtime advances at (must match the economy ruleset).
    pub tick_rate: u32,
    /// Ticks in one full day/night cycle (>0), lowered from the #814/#827 cycle length.
    pub day_length_ticks: u64,
    /// Full-daylight per-unit sight radius, in milli-metres (#818 unit sight / #827).
    pub base_sight_radius_mm: u32,
    /// Fraction of the base sight removed at full midnight, per-mille (0..=1000).
    pub night_sight_penalty_permille: u16,
    /// World milli-metres spanned by one fog grid cell (>0), for mm->cell conversion.
    pub fog_cell_size_mm: u32,
    /// Fog grid width in cells (>0).
    pub fog_grid_width: u32,
    /// Fog grid height in cells (>0).
    pub fog_grid_height: u32,
    /// Deterministic seed the match/economy sims are constructed with.
    pub match_seed: u64,
    pub constants_fingerprint: String,
}

impl LoweredRuntimeConstants {
    /// The day/night sim configuration these constants describe (#848 seam input).
    pub fn time_of_day_config(&self) -> TimeOfDayConfig {
        TimeOfDayConfig {
            day_length_ticks: self.day_length_ticks,
            base_sight_radius_mm: self.base_sight_radius_mm,
            night_sight_penalty_permille: self.night_sight_penalty_permille,
        }
    }

    /// fnv1a64 over the canonical RON with the fingerprint field cleared -- the same
    /// idiom the economy ruleset uses. Any mutated field changes this value.
    pub fn compute_fingerprint(&self) -> Result<String, EngineError> {
        let mut preimage = self.clone();
        preimage.constants_fingerprint.clear();
        let ron = litd_hash::to_stable_ron(&preimage).map_err(|error| {
            EngineError::SerializationFailed {
                format: "ron",
                reason: format!("encode runtime constants RON failed: {error}"),
            }
        })?;
        Ok(litd_hash::fnv1a64_hex(ron.as_bytes()))
    }

    pub fn validate(&self) -> Result<(), EngineError> {
        if self.schema != LITD_RUNTIME_CONSTANTS_SCHEMA {
            return datasets_error(
                "constants.schema",
                format!(
                    "expected {LITD_RUNTIME_CONSTANTS_SCHEMA}, got {}",
                    self.schema
                ),
            );
        }
        if self.tick_rate == 0 {
            return datasets_error("constants.tick_rate", "tick_rate must be non-zero");
        }
        if self.day_length_ticks == 0 {
            return datasets_error("constants.day_length_ticks", "day_length_ticks must be > 0");
        }
        if self.night_sight_penalty_permille > 1000 {
            return datasets_error(
                "constants.night_sight_penalty_permille",
                "must be within 0..=1000",
            );
        }
        if self.fog_cell_size_mm == 0 {
            return datasets_error("constants.fog_cell_size_mm", "must be non-zero");
        }
        if self.fog_grid_width == 0 || self.fog_grid_height == 0 {
            return datasets_error("constants.fog_grid", "fog grid dims must be non-zero");
        }
        if u64::from(self.fog_grid_width) * u64::from(self.fog_grid_height) > u64::from(u32::MAX) {
            return datasets_error("constants.fog_grid", "fog grid cell count exceeds u32");
        }
        let expected = self.compute_fingerprint()?;
        if self.constants_fingerprint != expected {
            return Err(EngineError::SerializedFingerprintMismatch {
                expected,
                actual: self.constants_fingerprint.clone(),
            });
        }
        Ok(())
    }
}

/// Author + lower a [`LoweredRuntimeConstants`] record: validate the integer tuning,
/// then stamp the deterministic fingerprint. The editor lowering valve calls this from
/// the authored #827 constants record; the in-Rust builder is not the production source.
#[allow(clippy::too_many_arguments)]
pub fn lower_runtime_constants(
    tick_rate: u32,
    day_length_ticks: u64,
    base_sight_radius_mm: u32,
    night_sight_penalty_permille: u16,
    fog_cell_size_mm: u32,
    fog_grid_width: u32,
    fog_grid_height: u32,
    match_seed: u64,
) -> Result<LoweredRuntimeConstants, EngineError> {
    let mut constants = LoweredRuntimeConstants {
        schema: LITD_RUNTIME_CONSTANTS_SCHEMA.to_string(),
        tick_rate,
        day_length_ticks,
        base_sight_radius_mm,
        night_sight_penalty_permille,
        fog_cell_size_mm,
        fog_grid_width,
        fog_grid_height,
        match_seed,
        constants_fingerprint: String::new(),
    };
    // Validate the raw fields first (fingerprint is still empty; validate() would
    // fail the fingerprint check, so run the structural checks by stamping then
    // validating the full record below).
    constants.constants_fingerprint = constants.compute_fingerprint()?;
    constants.validate()?;
    Ok(constants)
}

/// The full lowered runtime datasets embedded in a runtime package. All three
/// sub-artifacts are already fingerprinted; the manifest fingerprint binds them
/// together so swapping one dataset for a differently-fingerprinted one is detected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeDatasetsManifest {
    pub schema: String,
    pub economy: LoweredEconomyRuleset,
    pub lowered_match: LoweredMatch,
    pub constants: LoweredRuntimeConstants,
    pub datasets_fingerprint: String,
}

impl RuntimeDatasetsManifest {
    /// Assemble a manifest from the three lowered artifacts and stamp the binding
    /// fingerprint. Each artifact must already carry its own valid fingerprint.
    pub fn assemble(
        economy: LoweredEconomyRuleset,
        lowered_match: LoweredMatch,
        constants: LoweredRuntimeConstants,
    ) -> Result<Self, EngineError> {
        let mut manifest = Self {
            schema: LITD_RUNTIME_DATASETS_SCHEMA.to_string(),
            economy,
            lowered_match,
            constants,
            datasets_fingerprint: String::new(),
        };
        manifest.datasets_fingerprint = manifest.compute_fingerprint();
        Ok(manifest)
    }

    /// fnv1a64 over the three sub-fingerprints in fixed order. Deterministic and
    /// path-free; the single value the negative control recomputes.
    pub fn compute_fingerprint(&self) -> String {
        let mut hasher = litd_hash::Fnv1a64::new();
        hasher.update(self.schema.as_bytes());
        hasher.update(self.economy.lowering_fingerprint.as_bytes());
        hasher.update(self.lowered_match.fingerprint.as_bytes());
        hasher.update(self.constants.constants_fingerprint.as_bytes());
        format!("{:016x}", hasher.finish())
    }
}

/// Fail-loud validation of the embedded runtime datasets, run at package validation
/// time in BOTH the editor (before write) and `litd-game` (before play). Re-derives
/// every fingerprint from the canonical bytes, so a sabotaged cost/handicap/sight
/// value is rejected with a typed error, never silently executed.
pub fn validate_runtime_datasets(manifest: &RuntimeDatasetsManifest) -> Result<(), EngineError> {
    if manifest.schema != LITD_RUNTIME_DATASETS_SCHEMA {
        return datasets_error(
            "schema",
            format!(
                "expected {LITD_RUNTIME_DATASETS_SCHEMA}, got {}",
                manifest.schema
            ),
        );
    }
    // Economy: structural validity + fingerprint re-derivation (the #1785 negative
    // control -- a tampered field changes the canonical RON and thus the fingerprint).
    validate_ruleset(&manifest.economy)?;
    let economy_ron = manifest.economy.to_canonical_ron()?;
    verify_lowered_economy_ron(&economy_ron, &manifest.economy.lowering_fingerprint)?;
    // Match blueprint: schema + sha256 + canonical round-trip (the #804 verifier).
    manifest.lowered_match.verify()?;
    // Runtime constants: structural + fingerprint.
    manifest.constants.validate()?;
    // Cross-consistency: the runtime advances all sims at one tick rate.
    if manifest.constants.tick_rate != manifest.economy.tick_rate {
        return datasets_error(
            "tick_rate",
            format!(
                "runtime constants tick_rate {} does not match economy ruleset tick_rate {}",
                manifest.constants.tick_rate, manifest.economy.tick_rate
            ),
        );
    }
    // Binding fingerprint: any swapped sub-dataset diverges here.
    let expected = manifest.compute_fingerprint();
    if manifest.datasets_fingerprint != expected {
        return Err(EngineError::SerializedFingerprintMismatch {
            expected,
            actual: manifest.datasets_fingerprint.clone(),
        });
    }
    Ok(())
}
