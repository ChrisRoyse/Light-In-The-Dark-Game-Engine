use serde::Serialize;

use crate::EditorMcpError;

pub fn stable_fingerprint<T: Serialize>(value: &T) -> Result<String, EditorMcpError> {
    let stable_ron = ron::ser::to_string_pretty(
        value,
        ron::ser::PrettyConfig::default()
            .new_line("\n".to_string())
            .indentor("  ".to_string())
            .compact_arrays(true),
    )
    .map_err(|error| EditorMcpError::SerializationFailed {
        format: "ron",
        reason: error.to_string(),
    })?;
    Ok(fingerprint_bytes(stable_ron.as_bytes()))
}

fn fingerprint_bytes(bytes: &[u8]) -> String {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}
