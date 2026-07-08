use calyx_core::{Anchor, AnchorKind, AnchorValue};
use litd_hash::sha256_hex;
use serde::Serialize;
use serde_json::json;

use crate::{
    EngineError,
    calyx_content::{EngineContentKind, EngineContentRecord, EngineContentSource},
};

use super::{
    InfernalDeepsPackagePolicy, InfernalDeepsPackageReadback, RPG_INFERNAL_DEEPS_SCHEMA,
    validate_infernal_deeps_readback,
};

pub fn infernal_deeps_content_records(
    policy: &InfernalDeepsPackagePolicy,
    readback: &InfernalDeepsPackageReadback,
) -> Result<Vec<EngineContentRecord>, EngineError> {
    validate_infernal_deeps_readback(policy, readback)?;
    Ok(vec![EngineContentRecord {
        kind: EngineContentKind::Lore,
        id: policy.package_id.clone(),
        display_name: policy.display_name.clone(),
        payload: json!({
            "schema": RPG_INFERNAL_DEEPS_SCHEMA,
            "source_issue": 1063,
            "surface_kind": "infernal_deeps_package",
            "readback": readback,
            "built_in_map_required": false,
            "grants_map_or_minimap": false,
            "grants_gps_markers": false,
        }),
        source: EngineContentSource {
            path: format!("rpg://infernal_deeps/{}", policy.package_id),
            author: "issue1063_infernal_deeps".to_string(),
            source_hash: serialize_sha256(readback)?,
        },
        anchors: vec![
            Anchor {
                kind: AnchorKind::TestPass,
                value: AnchorValue::Bool(true),
                source: "issue1063_infernal_deeps".to_string(),
                observed_at: 1_786_000_000,
                confidence: 1.0,
            },
            Anchor {
                kind: AnchorKind::Reward,
                value: AnchorValue::Number(f64::from(readback.highest_power_rating_milli)),
                source: "issue1063_infernal_deeps".to_string(),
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
            reason: format!("serialize Infernal Deeps content: {error}"),
        })
}
