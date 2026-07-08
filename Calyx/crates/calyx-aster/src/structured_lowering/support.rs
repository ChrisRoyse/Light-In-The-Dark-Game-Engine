use calyx_core::{CalyxError, LedgerRef, Result};
use serde_json::Value;

use super::core::CALYX_STRUCTURED_LOWERING_INVALID;

const MAX_TOKEN_BYTES: usize = 128;

pub(super) fn validate_payload(value: &Value) -> Result<()> {
    match value {
        Value::Object(map) if !map.is_empty() => Ok(()),
        _ => Err(lowering_error(
            "structured lowering payload must be a non-empty object",
        )),
    }
}

pub(super) fn validate_artifact_id(value: &str) -> Result<()> {
    validate_hash("artifact_id", value)
}

pub(super) fn validate_hash(field: &str, value: &str) -> Result<()> {
    if value.len() == 64 && value.chars().all(|ch| ch.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(lowering_error(format!(
            "structured lowering {field} must be a 64-char hex BLAKE3 digest"
        )))
    }
}

pub(super) fn validate_token(field: &str, value: &str) -> Result<()> {
    let bytes = value.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_TOKEN_BYTES {
        return Err(lowering_error(format!(
            "structured lowering {field} must be 1..={MAX_TOKEN_BYTES} bytes"
        )));
    }
    if bytes
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'))
    {
        Ok(())
    } else {
        Err(lowering_error(format!(
            "structured lowering {field} must be stable ASCII"
        )))
    }
}

pub(super) fn validate_ledger_ref(ledger_ref: &LedgerRef) -> Result<()> {
    if ledger_ref.hash.iter().any(|byte| *byte != 0) {
        Ok(())
    } else {
        Err(lowering_error(
            "structured lowered artifact LedgerRef must carry a non-zero hash",
        ))
    }
}

pub(super) fn artifact_id_bytes(artifact_id: &str) -> Result<[u8; 32]> {
    validate_artifact_id(artifact_id)?;
    let mut out = [0_u8; 32];
    for (index, chunk) in artifact_id.as_bytes().chunks_exact(2).enumerate() {
        out[index] = (hex_value(chunk[0])? << 4) | hex_value(chunk[1])?;
    }
    Ok(out)
}

fn hex_value(byte: u8) -> Result<u8> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(lowering_error("artifact_id contains non-hex byte")),
    }
}

pub(super) fn lowering_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_STRUCTURED_LOWERING_INVALID,
        message: message.into(),
        remediation: "lower structured intelligence through a deterministic, fingerprinted artifact",
    }
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
