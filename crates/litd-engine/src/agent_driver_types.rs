//! Types shared by the out-of-band agent driver (#1454).
//!
//! Split out of [`crate::agent_driver`] so that the *pure* half of the driver — system-prompt
//! rendering and tolerant wire extraction ([`crate::agent_driver_support`]) — compiles and is
//! unit-tested under the DEFAULT feature set, with no `calyx-agent` HTTP client and no secret in
//! sight. The transport-bound half lives behind the `agent-service` feature.
//!
//! Nothing here depends on `calyx-agent`: [`AgentDriverError::Transport`] carries the transport's
//! stable *code* and its already-redacted *message* as plain strings, so this type is free of the
//! HTTP client and safe to compile into the default engine graph.

use crate::agent_response_gate::EngineAgentResponseError;

/// Machine-readable code for a prompt that exceeded the driver's local byte guard.
pub const DRIVER_PROMPT_TOO_LARGE: &str = "LITD-AGENT-DRIVER-PROMPT-TOO-LARGE";
/// Machine-readable code for a provider 2xx body that was not decodable chat-completion JSON.
pub const DRIVER_MALFORMED_PROVIDER_BODY: &str = "LITD-AGENT-DRIVER-MALFORMED-PROVIDER-BODY";
/// Machine-readable code for a genuine gate-infrastructure failure (not a refusal).
pub const DRIVER_GATE_FAILED: &str = "LITD-AGENT-DRIVER-GATE-FAILED";
/// Machine-readable code for a backend that could not be configured from the environment.
pub const DRIVER_BACKEND_UNCONFIGURED: &str = "LITD-AGENT-DRIVER-BACKEND-UNCONFIGURED";

/// Upper bound, in bytes, on the *user* prompt the driver will forward to the provider.
///
/// A local, fail-loud guard — NOT the provider's context limit. Its whole purpose is to convert a
/// runaway prompt into a structured refusal *before* a byte leaves the process, so an oversized
/// activation cannot silently burn a real API call. 32 KiB is far above any legitimate NPC/agent
/// activation prompt and far below anything that could be mistaken for normal input.
pub const MAX_USER_PROMPT_BYTES: usize = 32 * 1024;

/// A fail-closed driver error.
///
/// Note the deliberate asymmetry, inherited from [`crate::agent_response_gate`]: a **refusal is not
/// an error**. `run_agent_turn` returns `Ok(readback)` with `admitted == false` when a well-formed
/// provider response is refused by one of the six gates. An `AgentDriverError` means the turn could
/// not be *adjudicated at all*: the prompt was rejected locally, the provider call failed, the
/// provider returned an undecodable body, or the gate itself is unusable.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AgentDriverError {
    /// The user prompt exceeded [`MAX_USER_PROMPT_BYTES`]. Refused before any byte left the process.
    #[error(
        "user prompt is {bytes} bytes, driver guard allows {max} ({code}); no provider call was made"
    )]
    PromptTooLarge {
        /// The offending prompt's byte length.
        bytes: usize,
        /// The configured ceiling.
        max: usize,
        /// Stable code ([`DRIVER_PROMPT_TOO_LARGE`]).
        code: &'static str,
    },
    /// The provider call failed, or its response violated the transport/wire contract.
    ///
    /// Carries the transport's stable code and its already-secret-redacted message verbatim, so the
    /// driver adds no new leak surface and callers can branch on the same codes the atom emits.
    #[error("provider transport failed [{code}]: {message}")]
    Transport {
        /// The `calyx_agent` stable error code (e.g. `CALYX_AGENT_TRANSPORT_HTTP_STATUS`).
        code: String,
        /// The redacted, human-readable transport message.
        message: String,
    },
    /// The provider answered 2xx but the body was not decodable chat-completion JSON.
    ///
    /// Distinct from a *truncation*: a truncated body is still JSON and is refused by the gate's
    /// wire-facts stage. This is a body that is not JSON at all — a hard provider-contract
    /// violation the driver cannot even turn into a wire response.
    #[error("provider returned an undecodable 2xx body ({DRIVER_MALFORMED_PROVIDER_BODY}): {0}")]
    MalformedProviderBody(String),
    /// The agent backend could not be configured (invalid/missing local-backend env, bad base URL).
    ///
    /// Carries the underlying `calyx_agent` stable code and its redacted message. This is a
    /// configuration failure BEFORE any call, distinct from [`Self::Transport`] (a call that ran and
    /// failed). Reserved for the ZERO-PAID local backend setup path.
    #[error("agent backend not configured [{code}]: {message}")]
    Backend {
        /// The `calyx_agent` stable error code (e.g. `CALYX_AGENT_SECRET_BASE_URL_INVALID`).
        code: String,
        /// The redacted, human-readable configuration message.
        message: String,
    },
    /// The admission gate itself could not run (bad policy, uncalibrated Ward profile, broken store).
    ///
    /// This is NOT a refused response — a refusal comes back as `Ok(readback)`.
    #[error("agent-response gate failed ({DRIVER_GATE_FAILED}): {0}")]
    Gate(#[from] EngineAgentResponseError),
}

impl AgentDriverError {
    /// The stable, machine-readable code. Branch on this, never on the message.
    pub fn code(&self) -> &str {
        match self {
            Self::PromptTooLarge { code, .. } => code,
            Self::Transport { code, .. } => code,
            Self::MalformedProviderBody(_) => DRIVER_MALFORMED_PROVIDER_BODY,
            Self::Backend { code, .. } => code,
            Self::Gate(_) => DRIVER_GATE_FAILED,
        }
    }
}
