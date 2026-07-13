//! Fail-loud error taxonomy for the WC3-parity runtime systems (#804). Kept local
//! to the `wc3` module (its own `code`/`remediation`) rather than growing the
//! frozen `EngineError` enum past the <500-line ratchet (#1466); every variant
//! still follows the house rule of a stable code + actionable remediation (#800).

use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum Wc3Error {
    #[error("wc3 config field {field} is invalid: {reason}")]
    InvalidConfig { field: String, reason: String },

    #[error("wc3 unit group {handle} does not exist (was it destroyed or never created?)")]
    GroupMissing { handle: u64 },

    #[error("wc3 special effect {handle} does not exist (destroyed or never created?)")]
    EffectMissing { handle: u64 },

    #[error("wc3 game-cache/hashtable key {mission}/{key} was not stored as a {expected}")]
    CacheTypeMismatch {
        mission: String,
        key: String,
        expected: String,
    },

    #[error(
        "wc3 save/load round-trip disagreed: {what} was {expected:#018x} before save but \
         {actual:#018x} after reload"
    )]
    SaveLoadMismatch {
        what: String,
        expected: u64,
        actual: u64,
    },

    #[error("wc3 snapshot bytes are corrupt: {reason}")]
    SnapshotCorrupt { reason: String },

    #[error("wc3 cinematic script is invalid: {reason}")]
    CinematicInvalid { reason: String },
}

impl Wc3Error {
    /// Stable machine code (house diagnostics style, mirrors `EngineError::code`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidConfig { .. } => "LITD-WC3-INVALID-CONFIG",
            Self::GroupMissing { .. } => "LITD-WC3-GROUP-MISSING",
            Self::EffectMissing { .. } => "LITD-WC3-EFFECT-MISSING",
            Self::CacheTypeMismatch { .. } => "LITD-WC3-CACHE-TYPE-MISMATCH",
            Self::SaveLoadMismatch { .. } => "LITD-WC3-SAVE-LOAD-MISMATCH",
            Self::SnapshotCorrupt { .. } => "LITD-WC3-SNAPSHOT-CORRUPT",
            Self::CinematicInvalid { .. } => "LITD-WC3-CINEMATIC-INVALID",
        }
    }

    /// Actionable fix text (house diagnostics style).
    pub fn remediation(&self) -> &'static str {
        match self {
            Self::InvalidConfig { .. } => {
                "Pass a value inside the documented WC3 bounds (player slot < 28, non-empty \
                 names, positive durations) before creating the object."
            }
            Self::GroupMissing { .. } => {
                "Create the group with UnitGroupRuntime::create_group before adding/ordering \
                 units, and stop referencing a handle after destroy_group."
            }
            Self::EffectMissing { .. } => {
                "Create the effect with add_effect_* and keep the returned handle; a destroyed \
                 or expired effect must not be referenced."
            }
            Self::CacheTypeMismatch { .. } => {
                "Read the key back with the same type it was stored with (store_integer -> \
                 get_integer), or check have_stored_* first."
            }
            Self::SaveLoadMismatch { .. } => {
                "The snapshot codec is lossy or non-canonical: ensure every sim/group/cache \
                 field is encoded and decoded in a fixed, order-independent order."
            }
            Self::SnapshotCorrupt { .. } => {
                "Reload from an intact snapshot; the magic/version/length framing did not \
                 validate, so the bytes were truncated or from another schema."
            }
            Self::CinematicInvalid { .. } => {
                "Give the cinematic monotonically non-decreasing keyframe/subtitle times and \
                 positive fade durations before playing it."
            }
        }
    }
}
