//! The provider's real, currently-served model ids — and nothing else.
//!
//! Model selection is the CALLER's decision (a tier choice), not a secret and not a config
//! file. The only thing this module enforces is that the id the caller picked is one the
//! provider actually serves. An unknown id fails closed with
//! [`codes::MODEL_UNSUPPORTED`][crate::error::codes::MODEL_UNSUPPORTED]; it is NEVER silently
//! coerced to a "close enough" model, because a silently-substituted model is a silently-wrong
//! answer.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{AgentError, Result, codes};

/// The fast/cheap tier.
pub const MODEL_FLASH: &str = "deepseek-v4-flash";
/// The high-capability tier.
pub const MODEL_PRO: &str = "deepseek-v4-pro";

/// Sanity ceiling on a local-backend model id. Not a provider limit -- a guard against a
/// pathological id, so a blank or runaway string still fails closed.
pub const MAX_LOCAL_MODEL_ID_LEN: usize = 128;

/// Which kind of backend a request targets.
///
/// This is the ZERO-PAID seam (doctrine #1717). A [`Remote`] backend is a paid provider whose
/// served-model list this atom knows and enforces; a [`Local`] backend is a free/local
/// OpenAI-compatible server (llama.cpp / vLLM / ...) that owns its own model catalog. The
/// distinction is derived purely from the base URL (loopback => [`Local`]), never from a flag a
/// caller could get wrong.
///
/// [`Remote`]: AgentBackendKind::Remote
/// [`Local`]: AgentBackendKind::Local
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentBackendKind {
    /// A remote paid provider (e.g. DeepSeek). Only the ids in [`AgentModel::ALL`] are accepted.
    Remote,
    /// A free/local OpenAI-compatible server. Any non-blank id its catalog serves is accepted.
    Local,
}

impl AgentBackendKind {
    /// Stable snake_case discriminant, for logs and JSON evidence.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Remote => "remote",
            Self::Local => "local",
        }
    }
}

impl fmt::Display for AgentBackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Validate a model id against the backend it will be sent to.
///
/// * [`AgentBackendKind::Remote`] enforces the exact served-id allowlist ([`AgentModel::parse`]);
///   a legacy alias such as `deepseek-chat` still fails closed, never coerced.
/// * [`AgentBackendKind::Local`] accepts any non-blank, whitespace-clean id up to
///   [`MAX_LOCAL_MODEL_ID_LEN`] bytes. The local server -- not this atom -- owns which open-weights
///   model an operator loaded, so second-guessing the id here would just break valid setups. A
///   blank or oversized id still fails closed: a local backend is a fail-loud path, not an
///   anything-goes one.
pub fn validate_model_id(id: &str, kind: AgentBackendKind) -> Result<()> {
    match kind {
        AgentBackendKind::Remote => AgentModel::parse(id).map(|_| ()),
        AgentBackendKind::Local => {
            if id.is_empty() || id.trim() != id || id.len() > MAX_LOCAL_MODEL_ID_LEN {
                return Err(AgentError::request(
                    codes::MODEL_LOCAL_ID_INVALID,
                    format!(
                        "local model id {id:?} must be non-blank, free of leading/trailing \
                         whitespace, and at most {MAX_LOCAL_MODEL_ID_LEN} bytes"
                    ),
                ));
            }
            Ok(())
        }
    }
}

/// A validated provider model id.
///
/// Constructing one of these is the only way to name a model in a typed request, so an
/// unsupported id cannot reach the wire by accident.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentModel {
    /// `deepseek-v4-flash`
    Flash,
    /// `deepseek-v4-pro`
    Pro,
}

impl AgentModel {
    /// Every model the provider serves. Live-verified against `GET /models`.
    pub const ALL: [AgentModel; 2] = [AgentModel::Flash, AgentModel::Pro];

    /// The exact wire id sent to the provider.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Flash => MODEL_FLASH,
            Self::Pro => MODEL_PRO,
        }
    }

    /// Validate a raw model id string against the real served ids.
    ///
    /// Fails closed on anything else — including legacy aliases such as `deepseek-chat`,
    /// which the provider deprecates and which must never be silently accepted.
    pub fn parse(id: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|model| model.as_str() == id)
            .ok_or_else(|| {
                AgentError::request(
                    codes::MODEL_UNSUPPORTED,
                    format!(
                        "model id {id:?} is not served by the provider; the only valid ids are {MODEL_FLASH:?} and {MODEL_PRO:?}"
                    ),
                )
            })
    }
}

impl fmt::Display for AgentModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_two_real_model_ids() {
        assert_eq!(AgentModel::parse(MODEL_FLASH).unwrap(), AgentModel::Flash);
        assert_eq!(AgentModel::parse(MODEL_PRO).unwrap(), AgentModel::Pro);
    }

    #[test]
    fn rejects_legacy_alias_without_coercion() {
        let err = AgentModel::parse("deepseek-chat").unwrap_err();
        assert_eq!(err.code(), codes::MODEL_UNSUPPORTED);
        assert!(err.message().contains("deepseek-chat"));
    }

    #[test]
    fn rejects_empty_and_near_miss_ids() {
        for bad in ["", "deepseek-v4", "DEEPSEEK-V4-PRO", " deepseek-v4-pro"] {
            let err = AgentModel::parse(bad).unwrap_err();
            assert_eq!(err.code(), codes::MODEL_UNSUPPORTED);
        }
    }

    #[test]
    fn remote_model_validation_uses_the_served_allowlist() {
        assert!(validate_model_id(MODEL_FLASH, AgentBackendKind::Remote).is_ok());
        let err = validate_model_id("deepseek-chat", AgentBackendKind::Remote).unwrap_err();
        assert_eq!(err.code(), codes::MODEL_UNSUPPORTED);
    }

    #[test]
    fn local_backend_accepts_any_open_weights_id_its_catalog_serves() {
        for id in [
            "qwen2.5-coder-7b-instruct",
            "llama-3.1-8b-instruct",
            "deepseek-chat", // legacy remote alias is a perfectly valid LOCAL id
            "Meta-Llama-3-70B-Instruct.Q4_K_M.gguf",
        ] {
            assert!(
                validate_model_id(id, AgentBackendKind::Local).is_ok(),
                "local id {id:?} should be accepted"
            );
        }
    }

    #[test]
    fn local_backend_still_fails_closed_on_blank_or_oversized_ids() {
        for bad in ["", "   ", " qwen \n"] {
            let err = validate_model_id(bad, AgentBackendKind::Local).unwrap_err();
            assert_eq!(err.code(), codes::MODEL_LOCAL_ID_INVALID, "bad={bad:?}");
        }
        let oversized = "m".repeat(MAX_LOCAL_MODEL_ID_LEN + 1);
        assert_eq!(
            validate_model_id(&oversized, AgentBackendKind::Local)
                .unwrap_err()
                .code(),
            codes::MODEL_LOCAL_ID_INVALID
        );
    }

    #[test]
    fn backend_kind_has_stable_discriminants() {
        assert_eq!(AgentBackendKind::Remote.as_str(), "remote");
        assert_eq!(AgentBackendKind::Local.as_str(), "local");
    }
}
