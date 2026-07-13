//! WC3-style object/game-data runtime (epic #802).
//!
//! The editor authors unit / ability / hero / item objects as flat string
//! property bags (see `litd-editor` `mcp_object_tools`: keys such as
//! `stats.hit_points`, `combat.damage`, `ability.kind`, `hero.strength`,
//! `item.charges`). Those bags are persisted to Calyx Aster and read back as an
//! `EditorDocument`. This module is the RUNTIME CONSUMER of that authored data:
//! it *lowers* a property bag into a typed, deterministic runtime record and
//! then simulates the object's in-game behaviour with integer-only arithmetic
//! (no floats, no RNG) so every result is reproducible and Full-State-Verifiable.
//!
//! Submodules (one per object-editor issue):
//! - [`unit`]    - #818 unit data (stats/art/sound/combat/movement/techtree) + combat/movement sim.
//! - [`ability`] - #819 ability system (passive/active/autocast + base templating) + cast sim.
//! - [`hero`]    - #820 hero system (STR/AGI/INT, XP/leveling, learnable abilities, revive).
//! - [`item`]    - #821 items (inventory, charges, pickup/drop, item abilities, stat bonuses).
//!
//! The lowering is the object-data equivalent of the sim `calyx_lowering` valve:
//! authored data crosses the boundary once, is validated loudly, and becomes
//! frozen runtime data the sim can trust.

use std::collections::BTreeMap;

use crate::EngineError;

#[path = "object_runtime_ability.rs"]
pub mod ability;
#[path = "object_runtime_hero.rs"]
pub mod hero;
#[path = "object_runtime_item.rs"]
pub mod item;
#[path = "object_runtime_unit.rs"]
pub mod unit;

pub const OBJECT_RUNTIME_SCHEMA: &str = "litd.engine.object_runtime.v1";

/// Loud, structured error for an object-runtime lowering/sim failure. The engine
/// error enum is a frozen, line-count-baselined file, so object-runtime failures
/// reuse the RPG stats config variant as a structured carrier; the `field` string
/// (always `object_runtime.<domain>.<name>`) is the actionable diagnostic.
pub(crate) fn object_runtime_error(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> EngineError {
    let field = format!("object_runtime.{}", field.into());
    let reason = reason.into();
    tracing::error!(
        target: "litd_engine::object_runtime",
        field = %field,
        reason = %reason,
        "invalid object-runtime lowering or simulation"
    );
    EngineError::RpgStatsInvalidConfig { field, reason }
}

/// Typed reader over an authored property bag. Every accessor fails loud with the
/// exact key and the reason, so a malformed authored object never silently
/// defaults to a wrong value in the sim.
pub struct AuthoredProps<'a> {
    domain: &'static str,
    object_id: &'a str,
    props: &'a BTreeMap<String, String>,
}

impl<'a> AuthoredProps<'a> {
    pub fn new(
        domain: &'static str,
        object_id: &'a str,
        props: &'a BTreeMap<String, String>,
    ) -> Self {
        Self {
            domain,
            object_id,
            props,
        }
    }

    fn err(&self, key: &str, reason: impl Into<String>) -> EngineError {
        object_runtime_error(
            format!("{}.{}", self.domain, key),
            format!("object {}: {}", self.object_id, reason.into()),
        )
    }

    pub fn opt_str(&self, key: &str) -> Option<&'a str> {
        self.props.get(key).map(String::as_str)
    }

    pub fn req_str(&self, key: &str) -> Result<&'a str, EngineError> {
        self.opt_str(key)
            .ok_or_else(|| self.err(key, format!("missing required string property `{key}`")))
    }

    pub fn opt_i64(&self, key: &str) -> Result<Option<i64>, EngineError> {
        match self.props.get(key) {
            None => Ok(None),
            Some(raw) => raw
                .trim()
                .parse::<i64>()
                .map(Some)
                .map_err(|error| self.err(key, format!("`{raw}` is not an i64: {error}"))),
        }
    }

    pub fn i64_or(&self, key: &str, default: i64) -> Result<i64, EngineError> {
        Ok(self.opt_i64(key)?.unwrap_or(default))
    }

    pub fn req_i64(&self, key: &str) -> Result<i64, EngineError> {
        self.opt_i64(key)?
            .ok_or_else(|| self.err(key, format!("missing required integer property `{key}`")))
    }

    pub fn req_nonneg_i64(&self, key: &str) -> Result<i64, EngineError> {
        let value = self.req_i64(key)?;
        if value < 0 {
            return Err(self.err(key, format!("`{value}` must be >= 0")));
        }
        Ok(value)
    }

    pub fn nonneg_i64_or(&self, key: &str, default: i64) -> Result<i64, EngineError> {
        let value = self.i64_or(key, default)?;
        if value < 0 {
            return Err(self.err(key, format!("`{value}` must be >= 0")));
        }
        Ok(value)
    }

    pub fn req_positive_i64(&self, key: &str) -> Result<i64, EngineError> {
        let value = self.req_i64(key)?;
        if value <= 0 {
            return Err(self.err(key, format!("`{value}` must be > 0")));
        }
        Ok(value)
    }

    pub fn positive_i64_or(&self, key: &str, default: i64) -> Result<i64, EngineError> {
        let value = self.i64_or(key, default)?;
        if value <= 0 {
            return Err(self.err(key, format!("`{value}` must be > 0")));
        }
        Ok(value)
    }

    pub fn req_u32(&self, key: &str) -> Result<u32, EngineError> {
        let value = self.req_nonneg_i64(key)?;
        u32::try_from(value).map_err(|_| self.err(key, format!("`{value}` does not fit in u32")))
    }

    pub fn u32_or(&self, key: &str, default: u32) -> Result<u32, EngineError> {
        match self.props.get(key) {
            None => Ok(default),
            Some(_) => self.req_u32(key),
        }
    }

    /// Parse a WC3-style damage field that is either a single integer (`"45"`) or
    /// an inclusive `min-max` range (`"45-55"`). Returns `(min, max)` with
    /// `min <= max`, both `>= 0`.
    pub fn damage_range(&self, key: &str) -> Result<(i64, i64), EngineError> {
        let raw = self.req_str(key)?.trim();
        let (min, max) = match raw.split_once('-') {
            None => {
                let value = raw
                    .parse::<i64>()
                    .map_err(|error| self.err(key, format!("`{raw}` is not an i64: {error}")))?;
                (value, value)
            }
            Some((lo, hi)) => {
                let lo = lo.trim().parse::<i64>().map_err(|error| {
                    self.err(key, format!("`{raw}` min `{lo}` is not an i64: {error}"))
                })?;
                let hi = hi.trim().parse::<i64>().map_err(|error| {
                    self.err(key, format!("`{raw}` max `{hi}` is not an i64: {error}"))
                })?;
                (lo, hi)
            }
        };
        if min < 0 || max < 0 {
            return Err(self.err(key, format!("`{raw}` damage bounds must be >= 0")));
        }
        if min > max {
            return Err(self.err(key, format!("`{raw}` min {min} exceeds max {max}")));
        }
        Ok((min, max))
    }

    /// Parse a pipe/comma/semicolon/space-separated reference list (tech-tree
    /// requirements, granted abilities), dropping blanks and the sentinel
    /// `none`. Order-preserving, de-duplicated.
    pub fn ref_list(&self, key: &str) -> Vec<String> {
        let Some(raw) = self.props.get(key) else {
            return Vec::new();
        };
        let mut seen = std::collections::BTreeSet::new();
        raw.split(['|', ',', ';', ' '])
            .map(str::trim)
            .filter(|token| !token.is_empty() && *token != "none")
            .filter(|token| seen.insert(token.to_string()))
            .map(str::to_string)
            .collect()
    }
}

#[cfg(test)]
#[path = "object_runtime_tests.rs"]
mod tests;
