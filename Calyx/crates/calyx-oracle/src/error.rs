//! Structured Oracle error catalog.

use std::error::Error;
use std::fmt;

use calyx_core::{CalyxError, CxId, LensId};

use crate::types::{DomainId, SufficiencyBound};

pub const CALYX_ORACLE_INSUFFICIENT: &str = "CALYX_ORACLE_INSUFFICIENT";
pub const CALYX_ORACLE_FLAKY_ANCHOR: &str = "CALYX_ORACLE_FLAKY_ANCHOR";
pub const CALYX_ORACLE_NO_RECURRENCE: &str = "CALYX_ORACLE_NO_RECURRENCE";
pub const CALYX_ORACLE_DOMAIN_NOT_FOUND: &str = "CALYX_ORACLE_DOMAIN_NOT_FOUND";
pub const CALYX_ORACLE_LEDGER_WRITE_FAILURE: &str = "CALYX_ORACLE_LEDGER_WRITE_FAILURE";
pub const CALYX_ORACLE_SLOT_CONFLICT: &str = "CALYX_ORACLE_SLOT_CONFLICT";
pub const CALYX_ORACLE_MECHANIC_NOT_FOUND: &str = "CALYX_ORACLE_MECHANIC_NOT_FOUND";
pub const CALYX_ORACLE_MECHANIC_GRAPH_INVALID: &str = "CALYX_ORACLE_MECHANIC_GRAPH_INVALID";
pub const CALYX_ORACLE_ARTIFACT_CODEC: &str = "CALYX_ORACLE_ARTIFACT_CODEC";
pub const CALYX_ORACLE_READINESS_INVALID_INPUT: &str = "CALYX_ORACLE_READINESS_INVALID_INPUT";

#[derive(Debug, Clone, PartialEq)]
pub enum OracleError {
    Insufficient {
        bound: SufficiencyBound,
    },
    FlakyAnchor {
        self_consistency: f32,
    },
    NoRecurrence {
        domain: DomainId,
    },
    DomainNotFound,
    LedgerWriteFailure,
    SlotConflict {
        overlap: Vec<LensId>,
        missing: Vec<LensId>,
        extra: Vec<LensId>,
        tag_mismatch: Vec<LensId>,
    },
    MechanicNotFound {
        collection: String,
        cx_id: CxId,
    },
    MechanicGraphInvalid {
        detail: String,
    },
    ArtifactCodec {
        detail: String,
    },
    ReadinessInvalidInput {
        detail: String,
    },
    AssayFailure {
        source: CalyxError,
    },
}

impl OracleError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Insufficient { .. } => CALYX_ORACLE_INSUFFICIENT,
            Self::FlakyAnchor { .. } => CALYX_ORACLE_FLAKY_ANCHOR,
            Self::NoRecurrence { .. } => CALYX_ORACLE_NO_RECURRENCE,
            Self::DomainNotFound => CALYX_ORACLE_DOMAIN_NOT_FOUND,
            Self::LedgerWriteFailure => CALYX_ORACLE_LEDGER_WRITE_FAILURE,
            Self::SlotConflict { .. } => CALYX_ORACLE_SLOT_CONFLICT,
            Self::MechanicNotFound { .. } => CALYX_ORACLE_MECHANIC_NOT_FOUND,
            Self::MechanicGraphInvalid { .. } => CALYX_ORACLE_MECHANIC_GRAPH_INVALID,
            Self::ArtifactCodec { .. } => CALYX_ORACLE_ARTIFACT_CODEC,
            Self::ReadinessInvalidInput { .. } => CALYX_ORACLE_READINESS_INVALID_INPUT,
            Self::AssayFailure { source } => source.code,
        }
    }

    pub fn remediation(&self) -> &'static str {
        match self {
            Self::Insufficient { .. } => "add outcome/execution lenses before prediction",
            Self::FlakyAnchor { .. } => {
                "re-measure the grounded oracle anchor and quarantine flaky outcomes"
            }
            Self::NoRecurrence { .. } => "collect grounded recurrence pairs for the domain",
            Self::DomainNotFound => "register the oracle domain before prediction",
            Self::LedgerWriteFailure => "retry after repairing the ledger write path",
            Self::SlotConflict { .. } => {
                "make clamp/free disjoint and exhaustive; tag clamped slots measured and free slots inferred or provisional"
            }
            Self::MechanicNotFound { .. } => {
                "write the mechanic node into the Aster graph before requesting a consequence preview"
            }
            Self::MechanicGraphInvalid { .. } => {
                "repair malformed mechanic nodes/edges and rerun the consequence preview"
            }
            Self::ArtifactCodec { .. } => {
                "quarantine the persisted oracle artifact and rebuild from source graph rows"
            }
            Self::ReadinessInvalidInput { .. } => {
                "provide a non-empty unique game-domain set and a non-empty readiness gate id"
            }
            Self::AssayFailure { source } => source.remediation,
        }
    }

    fn message(&self) -> String {
        match self {
            Self::Insufficient { bound } => format!(
                "I(panel;oracle)={} is below the domain requirement; sufficient={}",
                bound.i_panel_oracle, bound.sufficient
            ),
            Self::FlakyAnchor { self_consistency } => format!(
                "oracle anchor self-consistency {self_consistency} is too low for a trusted ceiling"
            ),
            Self::NoRecurrence { domain } => {
                format!("domain {domain} lacks enough grounded recurrence evidence")
            }
            Self::DomainNotFound => "oracle domain was not found".to_string(),
            Self::LedgerWriteFailure => "oracle provenance ledger write failed".to_string(),
            Self::SlotConflict {
                overlap,
                missing,
                extra,
                tag_mismatch,
            } => format!(
                "completion slot partition conflict: overlap=[{}], missing=[{}], extra=[{}], tag_mismatch=[{}]",
                format_lens_ids(overlap),
                format_lens_ids(missing),
                format_lens_ids(extra),
                format_lens_ids(tag_mismatch)
            ),
            Self::MechanicNotFound { collection, cx_id } => {
                format!("mechanic node {cx_id} was not found in graph collection {collection}")
            }
            Self::MechanicGraphInvalid { detail } => {
                format!("mechanics consequence graph is invalid: {detail}")
            }
            Self::ArtifactCodec { detail } => {
                format!("oracle artifact codec failure: {detail}")
            }
            Self::ReadinessInvalidInput { detail } => {
                format!("super-intelligence readiness input is invalid: {detail}")
            }
            Self::AssayFailure { source } => {
                format!("assay sufficiency evidence unavailable: {}", source.message)
            }
        }
    }
}

fn format_lens_ids(ids: &[LensId]) -> String {
    ids.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

impl fmt::Display for OracleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}: {}; remediation: {}",
            self.code(),
            self.message(),
            self.remediation()
        )
    }
}

impl Error for OracleError {}

impl From<CalyxError> for OracleError {
    fn from(source: CalyxError) -> Self {
        Self::AssayFailure { source }
    }
}

impl From<OracleError> for CalyxError {
    fn from(error: OracleError) -> Self {
        match error {
            OracleError::AssayFailure { source } => source,
            other => Self {
                code: other.code(),
                message: other.message(),
                remediation: other.remediation(),
            },
        }
    }
}
