//! The out-of-band agent driver: the ONE reusable path from an activation prompt to a gated,
//! lowered order (#1454).
//!
//! # The wiring this closes
//!
//! Two proven halves already existed and never touched:
//!
//! * [`calyx_agent`] — the fail-closed DeepSeek transport atom (#1549). Prompt in, validated
//!   completion (or structured error) out. Knows nothing about games.
//! * [`crate::agent_response_gate`] — the admission choke point (#1548). Untrusted provider bytes
//!   in, a gated [`SimOrder`] (or a refusal ledger row) out. Knows nothing about HTTP.
//!
//! Between them sat a gap every consumer had to bridge by hand: render the agent prompt, call the
//! transport, extract the wire facts, feed the gate. That bridge lived only inside an FSV harness.
//! [`run_agent_turn`] is that bridge, promoted to a reusable engine function so the co-writer, NPC
//! minds, and the Immortal director compose on ONE call site instead of three copies.
//!
//! # Out of band, by construction
//!
//! This module is behind the `agent-service` feature, which is the ONLY thing that links
//! `calyx-agent` (an HTTP client) into the engine. The default build has neither the feature nor
//! the client, so "the sim cannot call a model from inside a tick" stays a compile-time fact, not a
//! review convention. A turn is driven from a tool/editor/offline context; its *output* — a
//! deterministic [`SimOrder`] behind six gates — is the only thing the sim ever sees.
//!
//! # What is and is not an error
//!
//! A **refusal is not an error**: a well-formed response the gate declines returns `Ok(readback)`
//! with `admitted == false` and a refusal ledger row on disk. [`AgentDriverError`] is reserved for
//! turns that could not be adjudicated at all — an oversized prompt, a failed provider call, an
//! undecodable body, or a broken gate.
//!
//! [`SimOrder`]: crate::sim_order::SimOrder

use calyx_agent::{AgentModel, AgentRequest, AgentTransport};

use crate::{
    agent_driver_support::{
        prompt_sha256, render_agent_system_prompt, wire_response_from_raw_body,
    },
    agent_driver_types::{AgentDriverError, MAX_USER_PROMPT_BYTES},
    agent_response_gate::{
        EngineAgentBinding, EngineAgentOrderEnvelope, EngineAgentResponseReadback,
        admit_agent_response,
    },
    calyx_persistence::EngineCalyxDatabase,
    calyx_ward_gate::EngineCalyxWardPolicy,
};

// Re-export the pure surface so callers get the whole driver from `litd_engine::agent_driver::*`.
pub use crate::agent_driver_support::binding_for_activation;
pub use crate::agent_driver_types::{
    AgentDriverError as DriverError, DRIVER_GATE_FAILED, DRIVER_MALFORMED_PROVIDER_BODY,
    DRIVER_PROMPT_TOO_LARGE,
};

/// One out-of-band agent turn: everything needed to prompt a model and adjudicate its answer.
///
/// The `binding`, `policy`, and `envelope` are the AUTHORED authority — the model restates the
/// binding and is checked for equality, and never sees the envelope at all. `user_prompt` is the
/// only per-turn free input (an activation summary, a designer instruction); the system prompt is
/// derived deterministically from the binding and policy.
#[derive(Debug, Clone, Copy)]
pub struct AgentTurnRequest<'a> {
    /// Row key for both the admission ledger and the order store. Must be non-empty.
    pub admission_id: &'a str,
    /// The validated model tier to call.
    pub model: AgentModel,
    /// The per-turn user prompt (e.g. an activation's rendered summary).
    pub user_prompt: &'a str,
    /// Output token budget for the provider call.
    pub max_tokens: u32,
    /// Sampling temperature. `0.0` is the grounded default.
    pub temperature: f64,
    /// The authored authority binding.
    pub binding: &'a EngineAgentBinding,
    /// The Ward policy scored against the response's free text.
    pub policy: &'a EngineCalyxWardPolicy,
    /// The deterministic numeric/verb envelope.
    pub envelope: &'a EngineAgentOrderEnvelope,
}

impl<'a> AgentTurnRequest<'a> {
    /// A turn with the grounded defaults: 1024 output tokens, temperature 0.0.
    pub fn new(
        admission_id: &'a str,
        model: AgentModel,
        user_prompt: &'a str,
        binding: &'a EngineAgentBinding,
        policy: &'a EngineCalyxWardPolicy,
        envelope: &'a EngineAgentOrderEnvelope,
    ) -> Self {
        Self {
            admission_id,
            model,
            user_prompt,
            max_tokens: 1024,
            temperature: 0.0,
            binding,
            policy,
            envelope,
        }
    }

    /// Override the output token budget.
    #[must_use]
    pub fn with_max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = max_tokens;
        self
    }

    /// Override the sampling temperature.
    #[must_use]
    pub fn with_temperature(mut self, temperature: f64) -> Self {
        self.temperature = temperature;
        self
    }
}

/// Drive one out-of-band agent turn end to end.
///
/// 1. Guard the prompt size locally (fail loud before any byte leaves the process).
/// 2. Render the system prompt from the binding + policy, embedding the proposal schema.
/// 3. Call the REAL provider via [`AgentTransport::complete_raw`] — the raw path, so the gate (not
///    the transport) owns the wire-facts verdict and can see a genuine truncation.
/// 4. Extract the wire facts tolerantly.
/// 5. Admit through the six-gate choke point, which persists the ledger row (always) and the order
///    row (iff an order was lowered).
///
/// Returns the admission readback for BOTH admitted and refused turns. Only an un-adjudicable turn
/// is an `Err`.
pub fn run_agent_turn(
    transport: &AgentTransport,
    database: &EngineCalyxDatabase,
    request: &AgentTurnRequest<'_>,
) -> Result<EngineAgentResponseReadback, AgentDriverError> {
    let user_bytes = request.user_prompt.len();
    if user_bytes > MAX_USER_PROMPT_BYTES {
        return Err(AgentDriverError::PromptTooLarge {
            bytes: user_bytes,
            max: MAX_USER_PROMPT_BYTES,
            code: DRIVER_PROMPT_TOO_LARGE,
        });
    }

    let system_prompt = render_agent_system_prompt(
        &request.binding.agent_id,
        request.binding.target_body.index(),
        &request.policy.allowed_terms,
    );
    let prompt_hash = prompt_sha256(&system_prompt, request.user_prompt);

    let agent_request = AgentRequest::new(request.model, system_prompt, request.user_prompt)
        .with_max_tokens(request.max_tokens)
        .with_temperature(request.temperature)
        .with_json_response(true);

    let raw =
        transport
            .complete_raw(&agent_request)
            .map_err(|error| AgentDriverError::Transport {
                code: error.code().to_string(),
                message: error.message().to_string(),
            })?;

    let wire = wire_response_from_raw_body(&raw.body, &prompt_hash)?;

    let readback = admit_agent_response(
        database,
        request.admission_id,
        request.binding,
        request.policy,
        request.envelope,
        &wire,
    )?;
    Ok(readback)
}
