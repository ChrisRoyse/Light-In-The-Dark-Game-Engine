use calyx_core::{Anchor, AnchorKind, AnchorValue};
use litd_hash::sha256_hex;
use serde::Serialize;
use serde_json::json;

use crate::{
    EngineError,
    calyx_content::{EngineContentKind, EngineContentRecord, EngineContentSource},
};

use super::{
    ImmortalCoembodimentPolicy, ImmortalCoembodimentReadback, RPG_IMMORTAL_COEMBODIMENT_SCHEMA,
    validate_immortal_coembodiment_readback,
};

pub fn immortal_coembodiment_content_records(
    policy: &ImmortalCoembodimentPolicy,
    readback: &ImmortalCoembodimentReadback,
) -> Result<Vec<EngineContentRecord>, EngineError> {
    validate_immortal_coembodiment_readback(policy, readback)?;
    Ok(vec![EngineContentRecord {
        kind: EngineContentKind::Agent,
        id: readback.session_id.clone(),
        display_name: format!("Immortal Co-Embodiment: {}", readback.public_identity),
        payload: json!({
            "schema": RPG_IMMORTAL_COEMBODIMENT_SCHEMA,
            "source_issue": 1046,
            "surface_kind": "immortal_coembodiment_session",
            "readback": readback,
            "built_in_map_required": false,
            "grants_map_or_minimap": false,
            "grants_gps_markers": false,
        }),
        source: EngineContentSource {
            path: format!("rpg://immortal_coembodiment/{}", readback.session_id),
            author: "issue1046_immortal_coembodiment".to_string(),
            source_hash: serialize_sha256(readback)?,
        },
        anchors: vec![
            Anchor {
                kind: AnchorKind::TestPass,
                value: AnchorValue::Bool(true),
                source: "issue1046_immortal_coembodiment".to_string(),
                observed_at: 1_786_000_000,
                confidence: 1.0,
            },
            Anchor {
                kind: AnchorKind::StyleHold,
                value: AnchorValue::Text(readback.public_identity.clone()),
                source: "issue1046_immortal_coembodiment".to_string(),
                observed_at: 1_786_000_000,
                confidence: 1.0,
            },
        ],
    }])
}

fn serialize_sha256<T: Serialize>(value: &T) -> Result<String, EngineError> {
    serde_json::to_vec(value)
        .map(|bytes| sha256_hex(&bytes))
        .map_err(|error| EngineError::SerializationFailed {
            format: "json",
            reason: format!("serialize Immortal co-embodiment content: {error}"),
        })
}
