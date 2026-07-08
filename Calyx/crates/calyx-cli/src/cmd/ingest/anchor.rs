use calyx_core::{AnchorKind, AnchorValue};

use super::parse::parse_bool;
use crate::error::{CliError, CliResult};

pub(crate) fn parse_anchor_kind(value: &str) -> CliResult<AnchorKind> {
    AnchorKind::from_grounding_token(value)
        .ok_or_else(|| CliError::usage(format!("unknown anchor kind {value}")))
}

pub(super) fn anchor_kind_key(kind: &AnchorKind) -> String {
    kind.grounding_key()
}

pub(super) fn parse_anchor_value(
    kind: &AnchorKind,
    raw_kind: &str,
    value: &str,
) -> CliResult<AnchorValue> {
    match raw_kind {
        "thumbs-up" => return Ok(AnchorValue::Bool(true)),
        "thumbs-down" => return Ok(AnchorValue::Bool(false)),
        _ => {}
    }
    match kind {
        AnchorKind::TestPass => parse_bool(value, "--value").map(AnchorValue::Bool),
        AnchorKind::Label(_) => Ok(AnchorValue::Enum(value.to_string())),
        AnchorKind::SpeakerMatch | AnchorKind::StyleHold => Ok(parse_general_value(value)),
        AnchorKind::Thumbs
        | AnchorKind::TieFormed
        | AnchorKind::Reward
        | AnchorKind::Recurrence => Ok(parse_general_value(value)),
    }
}

fn parse_general_value(value: &str) -> AnchorValue {
    if let Ok(parsed) = value.parse::<bool>() {
        return AnchorValue::Bool(parsed);
    }
    if let Ok(parsed) = value.parse::<f64>()
        && parsed.is_finite()
    {
        return AnchorValue::Number(parsed);
    }
    AnchorValue::Text(value.to_string())
}
