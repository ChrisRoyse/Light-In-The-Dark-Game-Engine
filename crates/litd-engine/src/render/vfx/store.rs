use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    EngineError,
    render::vfx::{VfxEffectAsset, VfxValidationReport, invalid_vfx_error, validate_effect},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VfxEffectFileReadback {
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
    pub validation: VfxValidationReport,
}

pub fn effect_to_json_bytes(effect: &VfxEffectAsset) -> Result<Vec<u8>, EngineError> {
    validate_effect(effect)?;
    serde_json::to_vec_pretty(effect).map_err(|error| EngineError::SerializationFailed {
        format: "vfx-effect-json",
        reason: error.to_string(),
    })
}

pub fn write_effect_json(
    path: impl AsRef<Path>,
    effect: &VfxEffectAsset,
) -> Result<VfxEffectFileReadback, EngineError> {
    let path = path.as_ref();
    let bytes = effect_to_json_bytes(effect)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            invalid_vfx_error(
                "file.parent",
                format!("failed to create {}: {error}", parent.display()),
            )
        })?;
    }
    fs::write(path, &bytes).map_err(|error| {
        invalid_vfx_error(
            "file.write",
            format!("failed to write {}: {error}", path.display()),
        )
    })?;
    let readback = read_effect_json(path)?;
    let expected_sha = sha256_hex(&bytes);
    if readback.sha256 != expected_sha {
        return Err(EngineError::SerializedFingerprintMismatch {
            expected: expected_sha,
            actual: readback.sha256,
        });
    }
    Ok(readback)
}

pub fn read_effect_json(path: impl AsRef<Path>) -> Result<VfxEffectFileReadback, EngineError> {
    let path = path.as_ref();
    let bytes = fs::read(path).map_err(|error| {
        invalid_vfx_error(
            "file.read",
            format!("failed to read {}: {error}", path.display()),
        )
    })?;
    let effect: VfxEffectAsset =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "vfx-effect-json",
            reason: format!("parse {}: {error}", path.display()),
        })?;
    let validation = validate_effect(&effect)?;
    Ok(VfxEffectFileReadback {
        path: path.to_path_buf(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        validation,
    })
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}
