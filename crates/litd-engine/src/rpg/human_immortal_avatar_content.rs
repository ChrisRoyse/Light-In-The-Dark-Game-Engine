use calyx_core::{Anchor, AnchorKind, AnchorValue};
use litd_hash::sha256_hex;
use serde::Serialize;
use serde_json::json;

use crate::{
    EngineError,
    calyx_content::{EngineContentKind, EngineContentRecord, EngineContentSource},
};

use super::{
    HumanImmortalAvatarEffect, HumanImmortalAvatarPolicy, HumanImmortalAvatarReadback,
    RPG_HUMAN_IMMORTAL_AVATAR_SCHEMA, validate_human_immortal_avatar_readback,
};

pub fn human_immortal_avatar_content_records(
    policy: &HumanImmortalAvatarPolicy,
    readback: &HumanImmortalAvatarReadback,
) -> Result<Vec<EngineContentRecord>, EngineError> {
    validate_human_immortal_avatar_readback(policy, readback)?;
    let mut records = vec![
        content_record(
            EngineContentKind::Agent,
            &readback.session_id,
            &format!("Human Immortal Avatar: {}", readback.public_identity),
            json!({
                "schema": RPG_HUMAN_IMMORTAL_AVATAR_SCHEMA,
                "source_issue": 1045,
                "surface_kind": "human_immortal_avatar_session",
                "readback": readback,
                "built_in_map_required": false,
                "grants_map_or_minimap": false,
                "grants_gps_markers": false,
            }),
        )?,
        content_record(
            EngineContentKind::Story,
            &format!("ledger.human_immortal_avatar.{}", readback.session_id),
            "Human Immortal Avatar Audit Ledger",
            json!({
                "schema": RPG_HUMAN_IMMORTAL_AVATAR_SCHEMA,
                "source_issue": 1045,
                "surface_kind": "human_immortal_avatar_audit_ledger",
                "session_id": readback.session_id,
                "admin_id": readback.admin_id,
                "public_identity": readback.public_identity,
                "command_count": readback.command_count,
                "audit_ledger_sha256": readback.audit_ledger_sha256,
                "built_in_map_required": false,
                "grants_map_or_minimap": false,
                "grants_gps_markers": false,
            }),
        )?,
    ];
    for effect in &readback.lowered_effects {
        records.push(effect_record(effect)?);
    }
    Ok(records)
}

fn effect_record(effect: &HumanImmortalAvatarEffect) -> Result<EngineContentRecord, EngineError> {
    content_record(
        EngineContentKind::Trigger,
        &effect.effect_id,
        "Human Immortal Avatar Effect",
        json!({
            "schema": RPG_HUMAN_IMMORTAL_AVATAR_SCHEMA,
            "source_issue": 1045,
            "surface_kind": "human_immortal_avatar_effect",
            "effect": effect,
            "built_in_map_required": false,
            "grants_map_or_minimap": false,
            "grants_gps_markers": false,
        }),
    )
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
            path: format!("rpg://human_immortal_avatar/{id}"),
            author: "issue1045_human_immortal_avatar".to_string(),
            source_hash: serialize_sha256(&payload)?,
        },
        anchors: vec![
            Anchor {
                kind: AnchorKind::TestPass,
                value: AnchorValue::Bool(true),
                source: "issue1045_human_immortal_avatar".to_string(),
                observed_at: 1_786_000_000,
                confidence: 1.0,
            },
            Anchor {
                kind: AnchorKind::StyleHold,
                value: AnchorValue::Text("acquired_maps_only".to_string()),
                source: "issue944_acquired_maps_only".to_string(),
                observed_at: 1_786_000_000,
                confidence: 1.0,
            },
        ],
    })
}

fn serialize_sha256<T: Serialize>(value: &T) -> Result<String, EngineError> {
    serde_json::to_vec(value)
        .map(|bytes| sha256_hex(&bytes))
        .map_err(|error| EngineError::SerializationFailed {
            format: "json",
            reason: format!("serialize human Immortal avatar content: {error}"),
        })
}
