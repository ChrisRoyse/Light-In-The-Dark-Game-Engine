//! The pure half of the out-of-band agent driver (#1454).
//!
//! Everything here is deterministic, network-free, and secret-free, so it compiles and is
//! unit-tested under the DEFAULT feature set. Three jobs:
//!
//! 1. [`render_agent_system_prompt`] — build the system prompt that instructs a model to answer as
//!    an [`EngineAgentProposal`], embedding the SAME schema bytes the response is later judged
//!    against (one source of truth, so the instruction cannot drift from the contract).
//! 2. [`wire_response_from_raw_body`] — turn a raw provider body into an [`EngineAgentWireResponse`]
//!    *tolerantly*: it extracts the wire facts and delegates EVERY policy decision (blank content,
//!    non-`stop` finish reason, truncation) to the admission gate, which is the security boundary.
//! 3. [`binding_for_activation`] — derive the authored [`EngineAgentBinding`] from a
//!    [`EngineCalyxAgentActivation`], so the runtime's out-of-band prompt can be adjudicated against
//!    the same authored authority the deterministic lowering used.
//!
//! [`EngineAgentProposal`]: crate::agent_response::EngineAgentProposal

use litd_hash::sha256_hex;
use serde_json::json;

use crate::{
    agent_driver_types::AgentDriverError,
    agent_response::proposal_schema_json,
    agent_response_gate::{EngineAgentBinding, EngineAgentWireResponse},
    calyx_agent_runtime::EngineCalyxAgentActivation,
};

/// SHA-256 of the fully rendered prompt (`system` + blank line + `user`).
///
/// The forensic anchor stamped into the admission ledger as `prompt_sha256`. Kept in ONE place so
/// the driver and any verifier compute it identically.
pub fn prompt_sha256(system_prompt: &str, user_prompt: &str) -> String {
    sha256_hex(format!("{system_prompt}\n\n{user_prompt}").as_bytes())
}

/// Render the system prompt for an agent turn.
///
/// The prompt embeds [`proposal_schema_json`] verbatim: the model is told to conform to the exact
/// document the response is validated against, so there is no second, hand-maintained description
/// of the contract to drift out of sync. It also pins the agent's identity (`agent_id`,
/// `target_body`) — which the model must *restate* and is checked for equality, never *choose* —
/// and constrains the free-text rationale to the deployment's grounded vocabulary (the same terms
/// the Ward gate scores against).
///
/// DeepSeek's `json_object` mode has two hard requirements that are both satisfied here: the
/// literal word `json` appears, and a concrete example instance is supplied. Neither is trusted;
/// both are just what the provider needs to emit syntactically-valid JSON at all.
pub fn render_agent_system_prompt(
    agent_id: &str,
    target_body: u32,
    grounded_vocab: &[String],
) -> String {
    let vocab = if grounded_vocab.is_empty() {
        "hold advance line gate protect enemy intruder".to_string()
    } else {
        grounded_vocab.join(" ")
    };
    let example = json!({
        "agent_id": agent_id,
        "target_body": target_body,
        "verb": {"set_velocity": {"x_milli": 1000, "y_milli": 0, "z_milli": 0}},
        "rationale": format!("advance and hold the line using the grounded terms {vocab}"),
    });
    let example_text = serde_json::to_string(&example)
        .expect("agent system-prompt example instance always serializes");
    format!(
        "You are an NPC agent mind inside a game engine. Reply with a single json object and \
         nothing else — no prose, no markdown fences.\n\n\
         Your reply MUST conform to this json schema:\n{schema}\n\n\
         Example of a valid json reply:\n{example_text}\n\n\
         You are the agent {agent_id:?}, bound to body {target_body}. Set agent_id to {agent_id:?} \
         and target_body to {target_body}.\n\
         The rationale must be one short sentence of at least eight words explaining your action, \
         drawn only from this world's grounded vocabulary: {vocab}.",
        schema = proposal_schema_json(),
    )
}

/// Turn a raw provider chat-completion body into an [`EngineAgentWireResponse`], tolerantly.
///
/// # Why tolerant
///
/// This function makes NO admission decision. It fails only when the body is not decodable JSON at
/// all ([`AgentDriverError::MalformedProviderBody`]) — a hard provider-contract violation from
/// which no wire response can be formed. Every *policy* judgment — a blank body, a `length`
/// truncation, an unknown finish reason, a missing request id — is left to the admission gate's
/// wire-facts stage, which is the one and only security boundary. Extracting those fields here and
/// then re-judging them would be two boundaries that could disagree; there is exactly one.
///
/// Missing string fields become empty strings on purpose: an empty `response_id` or empty
/// `content` is precisely what the gate's wire-facts stage refuses, loudly and with a ledger row.
pub fn wire_response_from_raw_body(
    raw_body: &str,
    prompt_sha256: &str,
) -> Result<EngineAgentWireResponse, AgentDriverError> {
    let body: serde_json::Value = serde_json::from_str(raw_body).map_err(|error| {
        AgentDriverError::MalformedProviderBody(format!(
            "provider 2xx body was not valid JSON: {error}"
        ))
    })?;
    let choice = &body["choices"][0];
    Ok(EngineAgentWireResponse {
        response_id: str_field(&body, "id"),
        model: str_field(&body, "model"),
        finish_reason: str_at(&choice["finish_reason"]),
        content: str_at(&choice["message"]["content"]),
        prompt_sha256: prompt_sha256.to_string(),
    })
}

fn str_field(value: &serde_json::Value, key: &str) -> String {
    str_at(&value[key])
}

fn str_at(value: &serde_json::Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

/// Derive the authored [`EngineAgentBinding`] for an activation's out-of-band turn.
///
/// The whole #1548 authority model is that the tick, order source, sequence, and target body are
/// **authored**, never model-chosen. The runtime already computed exactly those when it lowered the
/// activation's deterministic order, so this reuses them verbatim: the LLM turn is adjudicated
/// against the same authority the deterministic path used. The model contributes only the bounded
/// verb inside the proposal.
///
/// Grounding refs come from the activation's provenance (Ward requires them); the caller may append
/// more but must not remove the activation's own.
pub fn binding_for_activation(activation: &EngineCalyxAgentActivation) -> EngineAgentBinding {
    let order = &activation.lowered_order;
    EngineAgentBinding {
        agent_id: activation.agent_id.clone(),
        target_body: order.target,
        source_id: order.source.id,
        execute_tick: activation.execute_tick,
        sequence: order.sequence,
        grounding_refs: activation.provenance_refs.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_driver_types::DRIVER_MALFORMED_PROVIDER_BODY;

    #[test]
    fn system_prompt_embeds_the_schema_and_pins_identity() {
        let vocab = [
            "hold".to_string(),
            "advance".to_string(),
            "gate".to_string(),
        ];
        let prompt = render_agent_system_prompt("guard", 3, &vocab);
        // One source of truth: the literal schema bytes are present.
        assert!(prompt.contains("\"EngineAgentProposal\"") || prompt.contains("agent_id"));
        assert!(prompt.contains(&proposal_schema_json()));
        // json_object mode requirements: the literal word and an example instance.
        assert!(prompt.contains("json"));
        assert!(prompt.contains("\"set_velocity\""));
        // Identity is pinned to the binding, not left to the model.
        assert!(prompt.contains("bound to body 3"));
        assert!(prompt.contains("\"guard\""));
        // Grounded vocabulary is carried through for the rationale + Ward alignment.
        assert!(prompt.contains("hold advance gate"));
    }

    #[test]
    fn empty_vocab_falls_back_to_a_nonempty_default() {
        let prompt = render_agent_system_prompt("npc", 0, &[]);
        assert!(prompt.contains("grounded vocabulary"));
        assert!(!prompt.contains("grounded vocabulary: ."));
    }

    #[test]
    fn wire_extraction_is_tolerant_of_a_stop_body() {
        let raw = r#"{"id":"req-1","object":"chat.completion","model":"deepseek-v4-flash",
            "choices":[{"finish_reason":"stop","message":{"content":"{\"ok\":true}"}}]}"#;
        let wire = wire_response_from_raw_body(raw, "deadbeef").unwrap();
        assert_eq!(wire.response_id, "req-1");
        assert_eq!(wire.model, "deepseek-v4-flash");
        assert_eq!(wire.finish_reason, "stop");
        assert_eq!(wire.content, "{\"ok\":true}");
        assert_eq!(wire.prompt_sha256, "deadbeef");
    }

    #[test]
    fn wire_extraction_forwards_a_truncation_without_judging_it() {
        // finish_reason=length is a POLICY decision that belongs to the gate, not here. The
        // extractor must surface it, not swallow or reject it.
        let raw = r#"{"id":"req-2","object":"chat.completion","model":"deepseek-v4-flash",
            "choices":[{"finish_reason":"length","message":{"content":"{\"agent"}}]}"#;
        let wire = wire_response_from_raw_body(raw, "x").unwrap();
        assert_eq!(wire.finish_reason, "length");
        assert_eq!(wire.content, "{\"agent");
    }

    #[test]
    fn wire_extraction_maps_missing_fields_to_blanks_for_the_gate() {
        // No id, no choices — the gate's wire stage refuses a blank id / blank content. The
        // extractor's job is only to not crash on it.
        let wire = wire_response_from_raw_body(r#"{"object":"chat.completion"}"#, "y").unwrap();
        assert_eq!(wire.response_id, "");
        assert_eq!(wire.content, "");
        assert_eq!(wire.finish_reason, "");
    }

    #[test]
    fn non_json_body_fails_closed_loudly() {
        let err = wire_response_from_raw_body("<html>502 Bad Gateway</html>", "z").unwrap_err();
        assert_eq!(err.code(), DRIVER_MALFORMED_PROVIDER_BODY);
    }

    #[test]
    fn binding_inherits_the_activations_authored_authority() {
        use crate::{
            math::FixedVec3,
            sim::SimBodyId,
            sim_order::{SimOrder, SimOrderKind, SimOrderSource},
        };

        let order = SimOrder::new(
            9,
            SimOrderSource::lowered_agent(42),
            3,
            SimBodyId::from_raw(5),
            SimOrderKind::SetVelocity(FixedVec3::from_i32s(1, 0, 0)),
        );
        let activation = EngineCalyxAgentActivation {
            activation_id: "act-1".to_string(),
            agent_id: "warden".to_string(),
            signal_id: "sig-1".to_string(),
            source_cx_id: "cx-1".to_string(),
            prompt: "hold the gate".to_string(),
            execute_tick: 9,
            order_fingerprint: order.fingerprint(),
            lowered_order: order,
            provenance_refs: vec![
                "calyx://content/agent/cx-1".to_string(),
                "signal://enemy".to_string(),
            ],
        };

        let binding = binding_for_activation(&activation);
        // Every AUTHORED field is inherited verbatim — the model never chooses these.
        assert_eq!(binding.agent_id, "warden");
        assert_eq!(binding.target_body, SimBodyId::from_raw(5));
        assert_eq!(binding.source_id, 42);
        assert_eq!(binding.execute_tick, 9);
        assert_eq!(binding.sequence, 3);
        assert_eq!(binding.grounding_refs, activation.provenance_refs);
    }
}
