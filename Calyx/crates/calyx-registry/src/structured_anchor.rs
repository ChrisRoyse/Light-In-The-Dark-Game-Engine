use std::collections::{BTreeMap, BTreeSet};

use calyx_core::{
    Anchor, AnchorKind, AnchorValue, CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Result,
    StructuredRecord, StructuredValue,
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StructuredAnchorExtraction {
    pub(crate) anchors: Vec<Anchor>,
    pub(crate) groups: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StructuredAnchorField {
    Kind,
    Value,
    Source,
    Confidence,
    ObservedAt,
}

#[derive(Clone, Debug, Default)]
struct StructuredAnchorGroup<'a> {
    kind: Option<(&'a str, &'a StructuredValue)>,
    value: Option<(&'a str, &'a StructuredValue)>,
    source: Option<(&'a str, &'a StructuredValue)>,
    confidence: Option<(&'a str, &'a StructuredValue)>,
    observed_at: Option<(&'a str, &'a StructuredValue)>,
}

pub(crate) fn extract_structured_anchors(
    record: &StructuredRecord,
) -> Result<StructuredAnchorExtraction> {
    let mut groups = BTreeMap::<String, StructuredAnchorGroup<'_>>::new();
    for (key, value) in &record.fields {
        let Some((group_key, field)) = classify_anchor_field(key)? else {
            continue;
        };
        let group = groups.entry(group_key).or_default();
        set_group_field(group, key, value, field)?;
    }

    let mut anchors = Vec::with_capacity(groups.len());
    let mut seen_kinds = BTreeSet::<AnchorKind>::new();
    let mut group_names = Vec::with_capacity(groups.len());
    for (group_name, group) in groups {
        let anchor = materialize_group(record, &group_name, group)?;
        if !seen_kinds.insert(anchor.kind.clone()) {
            return Err(structured_anchor_error(format!(
                "structured outcome group {group_name} duplicates anchor kind {} on entity {}",
                anchor.kind.grounding_key(),
                record.entity_type
            )));
        }
        group_names.push(group_name);
        anchors.push(anchor);
    }
    Ok(StructuredAnchorExtraction {
        anchors,
        groups: group_names,
    })
}

fn classify_anchor_field(key: &str) -> Result<Option<(String, StructuredAnchorField)>> {
    let parts = key.split('.').collect::<Vec<_>>();
    if parts.len() < 2 {
        return Ok(None);
    }
    let has_anchor_namespace = parts[..parts.len() - 1]
        .iter()
        .any(|part| *part == "anchor" || *part == "outcome");
    if !has_anchor_namespace {
        return Ok(None);
    }
    let Some(field) = StructuredAnchorField::from_token(parts[parts.len() - 1]) else {
        return Err(structured_anchor_error(format!(
            "unsupported structured outcome anchor field {key}; expected .kind/.anchor_kind, .value/.anchor_value, .source, .confidence, or .observed_at/.observed_at_ms"
        )));
    };
    let group = parts[..parts.len() - 1].join(".");
    if group.trim().is_empty() {
        return Err(structured_anchor_error(format!(
            "structured outcome anchor field {key} has empty group"
        )));
    }
    Ok(Some((group, field)))
}

impl StructuredAnchorField {
    fn from_token(value: &str) -> Option<Self> {
        Some(match value {
            "kind" | "anchor_kind" => Self::Kind,
            "value" | "anchor_value" => Self::Value,
            "source" => Self::Source,
            "confidence" => Self::Confidence,
            "observed_at" | "observed_at_ms" => Self::ObservedAt,
            _ => return None,
        })
    }
}

fn set_group_field<'a>(
    group: &mut StructuredAnchorGroup<'a>,
    key: &'a str,
    value: &'a StructuredValue,
    field: StructuredAnchorField,
) -> Result<()> {
    let target = match field {
        StructuredAnchorField::Kind => &mut group.kind,
        StructuredAnchorField::Value => &mut group.value,
        StructuredAnchorField::Source => &mut group.source,
        StructuredAnchorField::Confidence => &mut group.confidence,
        StructuredAnchorField::ObservedAt => &mut group.observed_at,
    };
    if target.replace((key, value)).is_some() {
        return Err(structured_anchor_error(format!(
            "duplicate structured outcome anchor field {key}"
        )));
    }
    Ok(())
}

fn materialize_group(
    record: &StructuredRecord,
    group_name: &str,
    group: StructuredAnchorGroup<'_>,
) -> Result<Anchor> {
    let (kind_key, kind_value) =
        required_group_field(record, group_name, "kind", group.kind.as_ref())?;
    let kind_token = required_text(kind_key, kind_value, "anchor kind")?;
    let kind = AnchorKind::from_grounding_token(kind_token).ok_or_else(|| {
        structured_anchor_error(format!(
            "structured outcome group {group_name} has unknown anchor kind {kind_token}"
        ))
    })?;

    let (value_key, value) =
        required_group_field(record, group_name, "value", group.value.as_ref())?;
    let anchor_value = anchor_value_from_structured(&kind, value_key, value)?;

    let (source_key, source_value) =
        required_group_field(record, group_name, "source", group.source.as_ref())?;
    let source = required_text(source_key, source_value, "anchor source")?.to_string();

    let (confidence_key, confidence_value) =
        required_group_field(record, group_name, "confidence", group.confidence.as_ref())?;
    let confidence = confidence_from_structured(confidence_key, confidence_value)?;

    let (observed_key, observed_value) = required_group_field(
        record,
        group_name,
        "observed_at",
        group.observed_at.as_ref(),
    )?;
    let observed_at = observed_at_from_structured(observed_key, observed_value)?;

    let anchor = Anchor {
        kind,
        value: anchor_value,
        source,
        observed_at,
        confidence,
    };
    anchor.validate_schema()?;
    Ok(anchor)
}

fn required_group_field<'a>(
    record: &StructuredRecord,
    group_name: &str,
    field: &str,
    value: Option<&(&'a str, &'a StructuredValue)>,
) -> Result<(&'a str, &'a StructuredValue)> {
    value.copied().ok_or_else(|| {
        structured_anchor_error(format!(
            "structured outcome group {group_name} on entity {} requires {field}",
            record.entity_type
        ))
    })
}

fn required_text<'a>(key: &str, value: &'a StructuredValue, role: &str) -> Result<&'a str> {
    let StructuredValue::Text(text) = value else {
        return Err(structured_anchor_error(format!(
            "structured field {key} for {role} must be text"
        )));
    };
    validate_single_line_text(key, text, role)?;
    Ok(text)
}

fn validate_single_line_text(key: &str, text: &str, role: &str) -> Result<()> {
    if text.trim() != text || text.is_empty() || text.contains(['\n', '\r', '\t']) {
        return Err(structured_anchor_error(format!(
            "structured field {key} for {role} must be non-empty, unpadded single-line text"
        )));
    }
    Ok(())
}

fn anchor_value_from_structured(
    kind: &AnchorKind,
    key: &str,
    value: &StructuredValue,
) -> Result<AnchorValue> {
    match kind {
        AnchorKind::TestPass => bool_anchor_value(key, value).map(AnchorValue::Bool),
        AnchorKind::Thumbs => thumbs_anchor_value(key, value).map(AnchorValue::Bool),
        AnchorKind::Label(_) => label_anchor_value(key, value).map(AnchorValue::Enum),
        AnchorKind::Reward => reward_anchor_value(key, value),
        AnchorKind::Recurrence => recurrence_anchor_value(key, value).map(AnchorValue::Number),
        AnchorKind::TieFormed | AnchorKind::SpeakerMatch | AnchorKind::StyleHold => {
            general_anchor_value(key, value)
        }
    }
}

fn bool_anchor_value(key: &str, value: &StructuredValue) -> Result<bool> {
    match value {
        StructuredValue::Bool(value) => Ok(*value),
        StructuredValue::Text(text) if text == "true" => Ok(true),
        StructuredValue::Text(text) if text == "false" => Ok(false),
        _ => Err(structured_anchor_error(format!(
            "structured field {key} must be a bool for test-pass anchors"
        ))),
    }
}

fn thumbs_anchor_value(key: &str, value: &StructuredValue) -> Result<bool> {
    match value {
        StructuredValue::Bool(value) => Ok(*value),
        StructuredValue::Text(text) => match text.as_str() {
            "true" | "thumbs-up" | "thumbs_up" | "up" | "positive" => Ok(true),
            "false" | "thumbs-down" | "thumbs_down" | "down" | "negative" => Ok(false),
            _ => Err(structured_anchor_error(format!(
                "structured field {key} must be thumbs-up/thumbs-down or bool text"
            ))),
        },
        _ => Err(structured_anchor_error(format!(
            "structured field {key} must be bool or text for thumbs anchors"
        ))),
    }
}

fn label_anchor_value(key: &str, value: &StructuredValue) -> Result<String> {
    let text = match value {
        StructuredValue::Text(text) => text.clone(),
        StructuredValue::Bool(value) => value.to_string(),
        StructuredValue::I64(value) => value.to_string(),
        StructuredValue::U64(value) => value.to_string(),
        StructuredValue::F64(value) if value.is_finite() => value.to_string(),
        StructuredValue::F64(_) => {
            return Err(structured_anchor_error(format!(
                "structured field {key} label value is NaN or Inf"
            )));
        }
        StructuredValue::Null | StructuredValue::Bytes(_) => {
            return Err(structured_anchor_error(format!(
                "structured field {key} cannot be null/bytes for label anchors"
            )));
        }
    };
    validate_single_line_text(key, &text, "anchor label value")?;
    Ok(text)
}

fn reward_anchor_value(key: &str, value: &StructuredValue) -> Result<AnchorValue> {
    match value {
        StructuredValue::Bool(value) => Ok(AnchorValue::Bool(*value)),
        StructuredValue::I64(value) => Ok(AnchorValue::Number(*value as f64)),
        StructuredValue::U64(value) => Ok(AnchorValue::Number(*value as f64)),
        StructuredValue::F64(value) if value.is_finite() => Ok(AnchorValue::Number(*value)),
        StructuredValue::Text(text) => {
            validate_single_line_text(key, text, "reward anchor value")?;
            let parsed = text.parse::<f64>().map_err(|error| {
                structured_anchor_error(format!(
                    "structured field {key} reward value must be finite numeric text: {error}"
                ))
            })?;
            if !parsed.is_finite() {
                return Err(structured_anchor_error(format!(
                    "structured field {key} reward value is NaN or Inf"
                )));
            }
            Ok(AnchorValue::Number(parsed))
        }
        StructuredValue::F64(_) => Err(structured_anchor_error(format!(
            "structured field {key} reward value is NaN or Inf"
        ))),
        StructuredValue::Null | StructuredValue::Bytes(_) => Err(structured_anchor_error(format!(
            "structured field {key} cannot be null/bytes for reward anchors"
        ))),
    }
}

fn recurrence_anchor_value(key: &str, value: &StructuredValue) -> Result<f64> {
    let parsed = match value {
        StructuredValue::I64(value) if *value >= 0 => *value as f64,
        StructuredValue::U64(value) => *value as f64,
        StructuredValue::F64(value) if value.is_finite() && *value >= 0.0 => *value,
        StructuredValue::Text(text) => {
            validate_single_line_text(key, text, "recurrence anchor value")?;
            let parsed = text.parse::<f64>().map_err(|error| {
                structured_anchor_error(format!(
                    "structured field {key} recurrence value must be non-negative numeric text: {error}"
                ))
            })?;
            if !parsed.is_finite() || parsed < 0.0 {
                return Err(structured_anchor_error(format!(
                    "structured field {key} recurrence value must be finite and non-negative"
                )));
            }
            parsed
        }
        _ => {
            return Err(structured_anchor_error(format!(
                "structured field {key} recurrence value must be finite and non-negative"
            )));
        }
    };
    Ok(parsed)
}

fn general_anchor_value(key: &str, value: &StructuredValue) -> Result<AnchorValue> {
    match value {
        StructuredValue::Bool(value) => Ok(AnchorValue::Bool(*value)),
        StructuredValue::I64(value) => Ok(AnchorValue::Number(*value as f64)),
        StructuredValue::U64(value) => Ok(AnchorValue::Number(*value as f64)),
        StructuredValue::F64(value) if value.is_finite() => Ok(AnchorValue::Number(*value)),
        StructuredValue::Text(text) => {
            validate_single_line_text(key, text, "anchor value")?;
            Ok(AnchorValue::Text(text.clone()))
        }
        StructuredValue::F64(_) => Err(structured_anchor_error(format!(
            "structured field {key} anchor value is NaN or Inf"
        ))),
        StructuredValue::Null | StructuredValue::Bytes(_) => Err(structured_anchor_error(format!(
            "structured field {key} cannot be null/bytes for anchor values"
        ))),
    }
}

fn confidence_from_structured(key: &str, value: &StructuredValue) -> Result<f32> {
    let parsed = match value {
        StructuredValue::I64(value) => *value as f32,
        StructuredValue::U64(value) => *value as f32,
        StructuredValue::F64(value) => *value as f32,
        StructuredValue::Text(text) => {
            validate_single_line_text(key, text, "anchor confidence")?;
            text.parse::<f32>().map_err(|error| {
                structured_anchor_error(format!(
                    "structured field {key} confidence must be numeric text: {error}"
                ))
            })?
        }
        StructuredValue::Bool(_) | StructuredValue::Null | StructuredValue::Bytes(_) => {
            return Err(structured_anchor_error(format!(
                "structured field {key} confidence must be numeric"
            )));
        }
    };
    if parsed.is_finite() && parsed > 0.0 && parsed <= 1.0 {
        return Ok(parsed);
    }
    Err(structured_anchor_error(format!(
        "structured field {key} confidence must be finite and within (0, 1]"
    )))
}

fn observed_at_from_structured(key: &str, value: &StructuredValue) -> Result<u64> {
    match value {
        StructuredValue::U64(value) => Ok(*value),
        StructuredValue::I64(value) if *value >= 0 => Ok(*value as u64),
        StructuredValue::Text(text) => {
            validate_single_line_text(key, text, "anchor observed_at")?;
            text.parse::<u64>().map_err(|error| {
                structured_anchor_error(format!(
                    "structured field {key} observed_at must be unsigned integer milliseconds: {error}"
                ))
            })
        }
        _ => Err(structured_anchor_error(format!(
            "structured field {key} observed_at must be unsigned integer milliseconds"
        ))),
    }
}

fn structured_anchor_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "provide explicit structured outcome anchor kind/value/source/confidence/observed_at fields or remove the incomplete outcome namespace",
    }
}
