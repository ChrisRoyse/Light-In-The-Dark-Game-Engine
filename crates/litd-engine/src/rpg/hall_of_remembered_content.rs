use calyx_core::{Anchor, AnchorKind, AnchorValue};
use litd_hash::sha256_hex;
use serde::Serialize;
use serde_json::json;

use crate::{
    EngineError,
    calyx_content::{EngineContentKind, EngineContentRecord, EngineContentSource},
};

use super::{
    HallMemorialReadback, HallOfRememberedPolicy, RPG_HALL_OF_REMEMBERED_SCHEMA,
    validate_hall_memorial_readback,
};

pub fn hall_memorial_content_records(
    policy: &HallOfRememberedPolicy,
    readback: &HallMemorialReadback,
) -> Result<Vec<EngineContentRecord>, EngineError> {
    validate_hall_memorial_readback(policy, readback)?;
    Ok(vec![
        content_record(
            EngineContentKind::Story,
            &readback.memorial_id,
            &format!("Memorial: {}", readback.character_name),
            json!({
                "schema": RPG_HALL_OF_REMEMBERED_SCHEMA,
                "source_issue": 1065,
                "surface_kind": "hall_memorial_record",
                "record": &readback.record,
                "built_in_map_required": false,
                "grants_map_or_minimap": false,
                "grants_gps_markers": false,
            }),
        )?,
        content_record(
            EngineContentKind::Lore,
            &format!(
                "surface.galdmere.hall.{}.{}",
                readback.character_id, readback.record.total_deaths
            ),
            &format!("Galdmere Hall Entry: {}", readback.character_name),
            json!({
                "schema": RPG_HALL_OF_REMEMBERED_SCHEMA,
                "source_issue": 1065,
                "surface_kind": "galdmere_mourning_wall_browser",
                "surface_id": policy.galdmere_surface_id,
                "memorial_id": readback.memorial_id,
                "mourning_wall_entry_id": readback.mourning_wall_entry_id,
                "browsable": true,
                "built_in_map_required": false,
                "grants_map_or_minimap": false,
                "grants_gps_markers": false,
            }),
        )?,
        content_record(
            EngineContentKind::Lore,
            &format!(
                "surface.online.hall.{}.{}",
                readback.character_id, readback.record.total_deaths
            ),
            &format!("Online Hall Entry: {}", readback.character_name),
            json!({
                "schema": RPG_HALL_OF_REMEMBERED_SCHEMA,
                "source_issue": 1065,
                "surface_kind": "online_hall_browser",
                "surface_id": policy.online_surface_id,
                "memorial_id": readback.memorial_id,
                "tribute_count": readback.tribute_count,
                "browsable": true,
                "built_in_map_required": false,
                "grants_map_or_minimap": false,
                "grants_gps_markers": false,
            }),
        )?,
    ])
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
            path: format!("rpg://hall_of_remembered/{id}"),
            author: "issue1065_hall_of_remembered".to_string(),
            source_hash: serialize_sha256(&payload)?,
        },
        anchors: vec![Anchor {
            kind: AnchorKind::TestPass,
            value: AnchorValue::Bool(true),
            source: "issue1065_hall_of_remembered".to_string(),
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
            reason: format!("serialize Hall of the Remembered content: {error}"),
        })
}
