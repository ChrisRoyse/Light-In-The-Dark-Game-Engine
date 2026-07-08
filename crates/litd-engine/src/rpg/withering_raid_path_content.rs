use calyx_core::{Anchor, AnchorKind, AnchorValue};
use litd_hash::sha256_hex;
use serde::Serialize;
use serde_json::json;

use crate::{
    EngineError,
    calyx_content::{EngineContentKind, EngineContentRecord, EngineContentSource},
};

use super::{
    InfernalAttritionPolicy, InfernalBossAgentPolicy, InfernalZonePolicy,
    RPG_WITHERING_RAID_PATH_SCHEMA, UndeathPolicy, WitheringRaidPathPolicy,
    validate_withering_raid_path_policy,
};

pub fn withering_raid_content_records(
    policy: &WitheringRaidPathPolicy,
    undeath: &UndeathPolicy,
    zones: &InfernalZonePolicy,
    bosses: &InfernalBossAgentPolicy,
    attrition: &InfernalAttritionPolicy,
) -> Result<Vec<EngineContentRecord>, EngineError> {
    validate_withering_raid_path_policy(policy, undeath, zones, bosses, attrition)?;
    let mut records = vec![
        content_record(
            EngineContentKind::Story,
            &policy.questline.questline_id,
            &policy.questline.display_name,
            json!({
                "schema": RPG_WITHERING_RAID_PATH_SCHEMA,
                "source_issue": 1064,
                "questline": &policy.questline,
                "built_in_map_required": false,
            }),
        )?,
        content_record(
            EngineContentKind::Trigger,
            &policy.raid.raid_id,
            &policy.raid.display_name,
            json!({
                "schema": RPG_WITHERING_RAID_PATH_SCHEMA,
                "source_issue": 1064,
                "raid": &policy.raid,
                "requires_faction_leader_order": policy.raid.faction_leader_order_required,
                "built_in_map_required": false,
            }),
        )?,
        content_record(
            EngineContentKind::Item,
            &policy.raid.target_item_of_power_id,
            "Rift-Shard",
            json!({
                "schema": RPG_WITHERING_RAID_PATH_SCHEMA,
                "source_issue": 1064,
                "target_faction_id": &policy.raid.target_faction_id,
                "item_of_power": true,
                "grants_map_or_minimap": false,
                "bypasses_withering_requirements": false,
            }),
        )?,
    ];
    for phase in &policy.raid.phases {
        records.push(content_record(
            EngineContentKind::Trigger,
            &phase.phase_id,
            &phase.display_name,
            json!({
                "schema": RPG_WITHERING_RAID_PATH_SCHEMA,
                "source_issue": 1064,
                "raid_id": &policy.raid.raid_id,
                "phase": phase,
                "built_in_map_required": false,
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
            path: format!("rpg://withering_raid_path/{id}"),
            author: "issue1064_withering_raid_path".to_string(),
            source_hash: serialize_sha256(&payload)?,
        },
        anchors: vec![Anchor {
            kind: AnchorKind::TestPass,
            value: AnchorValue::Bool(true),
            source: "issue1064_withering_raid_path".to_string(),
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
            reason: format!("serialize withering raid content: {error}"),
        })
}
