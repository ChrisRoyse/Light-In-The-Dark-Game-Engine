use calyx_core::{Anchor, AnchorKind, AnchorValue};
use litd_hash::sha256_hex;
use serde::Serialize;
use serde_json::json;

use crate::{
    EngineError,
    calyx_content::{EngineContentKind, EngineContentRecord, EngineContentSource},
};

use super::{
    RPG_SKILLED_REWARD_SCHEMA, SkilledRewardPolicy, SkilledRewardReadback,
    validate_skilled_reward_readback,
};

pub fn skilled_reward_content_records(
    policy: &SkilledRewardPolicy,
    readback: &SkilledRewardReadback,
) -> Result<Vec<EngineContentRecord>, EngineError> {
    validate_skilled_reward_readback(policy, readback)?;
    let mut records = vec![
        content_record(
            EngineContentKind::Lore,
            &policy.server_policy_id,
            "Skilled Play Reward Policy",
            json!({
                "schema": RPG_SKILLED_REWARD_SCHEMA,
                "source_issue": 1047,
                "surface_kind": "reward_policy",
                "policy": policy,
                "built_in_map_required": false,
                "grants_map_or_minimap": false,
                "grants_gps_markers": false,
            }),
        )?,
        content_record(
            EngineContentKind::Story,
            &format!("ledger.skill_reward.{}", readback.candidate_id),
            "Skilled Play Reward Ledger",
            json!({
                "schema": RPG_SKILLED_REWARD_SCHEMA,
                "source_issue": 1047,
                "surface_kind": "reward_ledger",
                "readback": readback,
                "built_in_map_required": false,
                "grants_map_or_minimap": false,
                "grants_gps_markers": false,
            }),
        )?,
    ];
    for effect in &readback.lowered_effects {
        records.push(content_record(
            EngineContentKind::Trigger,
            &effect.reward_id,
            "Skilled Play Reward Effect",
            json!({
                "schema": RPG_SKILLED_REWARD_SCHEMA,
                "source_issue": 1047,
                "surface_kind": "reward_effect",
                "effect": effect,
                "built_in_map_required": false,
                "grants_map_or_minimap": false,
                "grants_gps_markers": false,
            }),
        )?);
    }
    Ok(records)
}

fn content_record(
    kind: EngineContentKind,
    id: &str,
    display_name: &str,
    payload: serde_json::Value,
) -> Result<EngineContentRecord, EngineError> {
    Ok(EngineContentRecord {
        kind,
        id: id.to_string(),
        display_name: display_name.to_string(),
        payload: payload.clone(),
        source: EngineContentSource {
            path: format!("rpg://skilled_rewards/{id}"),
            author: "issue1047_skilled_rewards".to_string(),
            source_hash: serialize_sha256(&payload)?,
        },
        anchors: vec![Anchor {
            kind: AnchorKind::TestPass,
            value: AnchorValue::Bool(true),
            source: "issue1047_skilled_rewards".to_string(),
            observed_at: 1_786_000_000,
            confidence: 1.0,
        }],
    })
}

fn serialize_sha256<T: Serialize>(value: &T) -> Result<String, EngineError> {
    serde_json::to_vec(value)
        .map(|bytes| sha256_hex(&bytes))
        .map_err(|error| EngineError::SerializationFailed {
            format: "json",
            reason: format!("serialize skilled rewards content: {error}"),
        })
}
