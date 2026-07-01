use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process,
};

use serde::{Deserialize, Serialize};

use crate::{
    EngineError,
    render::vfx::{
        VFX_EFFECT_SCHEMA_VERSION, VfxEffectAsset, VfxValidationReport, effect_to_json_bytes,
        invalid_vfx, invalid_vfx_error, validate_effect,
    },
};

use super::store::sha256_hex;

pub const VFX_EFFECT_MEDIA_TYPE: &str = "application/vnd.litd.vfx.effect.v1+json";
pub const VFX_EFFECT_STORE_PREFIX: &str = "particles";
pub const VFX_EFFECT_DIGEST_ALGORITHM: &str = "sha256";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VfxEffectDescriptor {
    pub media_type: String,
    pub effect_id: String,
    pub schema_version: u32,
    pub digest: String,
    pub size: u64,
    pub store_relative_path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VfxEffectStoreReadback {
    pub descriptor: VfxEffectDescriptor,
    pub object_path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
    pub effect: VfxEffectAsset,
    pub validation: VfxValidationReport,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VfxEffectStoreWriteback {
    pub descriptor: VfxEffectDescriptor,
    pub object_path: PathBuf,
    pub deduplicated: bool,
    pub readback: VfxEffectStoreReadback,
}

impl VfxEffectDescriptor {
    pub fn new(
        effect_id: impl Into<String>,
        schema_version: u32,
        digest: impl Into<String>,
        size: u64,
    ) -> Result<Self, EngineError> {
        let digest = digest.into();
        let sha256 = digest_sha256(&digest)?;
        let mut descriptor = Self {
            media_type: VFX_EFFECT_MEDIA_TYPE.to_string(),
            effect_id: effect_id.into(),
            schema_version,
            digest,
            size,
            store_relative_path: effect_store_relative_path(&sha256)?,
        };
        let verified = validate_effect_descriptor(&descriptor)?;
        descriptor.store_relative_path = effect_store_relative_path(&verified)?;
        Ok(descriptor)
    }

    pub fn from_effect_bytes(
        effect: &VfxEffectAsset,
        sha256: &str,
        size: u64,
    ) -> Result<Self, EngineError> {
        Self::new(
            effect.effect_id.clone(),
            effect.schema_version,
            format!("{VFX_EFFECT_DIGEST_ALGORITHM}:{sha256}"),
            size,
        )
    }

    pub fn sha256(&self) -> Result<String, EngineError> {
        validate_effect_descriptor(self)
    }
}

pub fn write_effect_to_content_store(
    root: impl AsRef<Path>,
    effect: &VfxEffectAsset,
) -> Result<VfxEffectStoreWriteback, EngineError> {
    let root = root.as_ref();
    validate_store_root(root)?;
    let bytes = effect_to_json_bytes(effect)?;
    let sha256 = sha256_hex(&bytes);
    let descriptor = VfxEffectDescriptor::from_effect_bytes(effect, &sha256, bytes.len() as u64)?;
    let object_path = effect_object_path(root, &sha256)?;

    let deduplicated = if object_path.exists() {
        verify_existing_object(&object_path, &bytes, &sha256)?;
        true
    } else {
        write_new_object(&object_path, &bytes, &sha256)?;
        false
    };

    let readback = read_effect_from_content_store(root, &descriptor)?;
    Ok(VfxEffectStoreWriteback {
        descriptor,
        object_path,
        deduplicated,
        readback,
    })
}

pub fn read_effect_from_content_store(
    root: impl AsRef<Path>,
    descriptor: &VfxEffectDescriptor,
) -> Result<VfxEffectStoreReadback, EngineError> {
    let root = root.as_ref();
    validate_store_root(root)?;
    let expected_sha256 = validate_effect_descriptor(descriptor)?;
    let object_path = effect_object_path(root, &expected_sha256)?;
    let bytes = fs::read(&object_path).map_err(|error| {
        invalid_vfx_error(
            "content_store.read",
            format!("failed to read {}: {error}", object_path.display()),
        )
    })?;
    let actual_size = bytes.len() as u64;
    if actual_size != descriptor.size {
        return invalid_vfx(
            "content_store.size",
            format!(
                "{} descriptor_size={} actual_size={actual_size}",
                object_path.display(),
                descriptor.size
            ),
        );
    }
    let actual_sha256 = sha256_hex(&bytes);
    if actual_sha256 != expected_sha256 {
        return invalid_vfx(
            "content_store.sha256",
            format!(
                "{} descriptor_digest={} actual_sha256={actual_sha256}",
                object_path.display(),
                descriptor.digest
            ),
        );
    }
    let effect: VfxEffectAsset =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "vfx-effect-json",
            reason: format!(
                "parse content store object {}: {error}",
                object_path.display()
            ),
        })?;
    if effect.effect_id != descriptor.effect_id {
        return invalid_vfx(
            "content_store.effect_id",
            format!(
                "{} descriptor_effect_id={} object_effect_id={}",
                object_path.display(),
                descriptor.effect_id,
                effect.effect_id
            ),
        );
    }
    if effect.schema_version != descriptor.schema_version {
        return invalid_vfx(
            "content_store.schema_version",
            format!(
                "{} descriptor_schema_version={} object_schema_version={}",
                object_path.display(),
                descriptor.schema_version,
                effect.schema_version
            ),
        );
    }
    let validation = validate_effect(&effect)?;
    Ok(VfxEffectStoreReadback {
        descriptor: descriptor.clone(),
        object_path,
        bytes: actual_size,
        sha256: actual_sha256,
        effect,
        validation,
    })
}

pub fn validate_effect_descriptor(descriptor: &VfxEffectDescriptor) -> Result<String, EngineError> {
    if descriptor.media_type != VFX_EFFECT_MEDIA_TYPE {
        return invalid_vfx(
            "content_store.media_type",
            format!(
                "expected {VFX_EFFECT_MEDIA_TYPE}, got {}",
                descriptor.media_type
            ),
        );
    }
    if descriptor.effect_id.trim().is_empty() {
        return invalid_vfx("content_store.effect_id", "effect_id must be non-empty");
    }
    if descriptor.schema_version != VFX_EFFECT_SCHEMA_VERSION {
        return invalid_vfx(
            "content_store.schema_version",
            format!(
                "expected {}, got {}",
                VFX_EFFECT_SCHEMA_VERSION, descriptor.schema_version
            ),
        );
    }
    if descriptor.size == 0 {
        return invalid_vfx("content_store.size", "descriptor size must be non-zero");
    }
    let sha256 = digest_sha256(&descriptor.digest)?;
    let expected_path = effect_store_relative_path(&sha256)?;
    if descriptor.store_relative_path != expected_path {
        return invalid_vfx(
            "content_store.relative_path",
            format!(
                "descriptor path {} must equal digest path {expected_path}",
                descriptor.store_relative_path
            ),
        );
    }
    Ok(sha256)
}

pub fn effect_store_relative_path(sha256: &str) -> Result<String, EngineError> {
    validate_sha256_hex(sha256)?;
    Ok(format!(
        "{VFX_EFFECT_STORE_PREFIX}/{VFX_EFFECT_DIGEST_ALGORITHM}/{}/{}",
        &sha256[..2],
        sha256
    ))
}

fn effect_object_path(root: &Path, sha256: &str) -> Result<PathBuf, EngineError> {
    validate_sha256_hex(sha256)?;
    Ok(root
        .join(VFX_EFFECT_STORE_PREFIX)
        .join(VFX_EFFECT_DIGEST_ALGORITHM)
        .join(&sha256[..2])
        .join(sha256))
}

fn write_new_object(path: &Path, bytes: &[u8], sha256: &str) -> Result<(), EngineError> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid_vfx_error("content_store.path", "object path has no parent"))?;
    fs::create_dir_all(parent).map_err(|error| {
        invalid_vfx_error(
            "content_store.parent",
            format!("failed to create {}: {error}", parent.display()),
        )
    })?;
    let temp_path = parent.join(format!("{sha256}.{}.tmp", process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp_path)
        .map_err(|error| {
            invalid_vfx_error(
                "content_store.temp.create",
                format!("failed to create {}: {error}", temp_path.display()),
            )
        })?;
    file.write_all(bytes).map_err(|error| {
        invalid_vfx_error(
            "content_store.temp.write",
            format!("failed to write {}: {error}", temp_path.display()),
        )
    })?;
    file.sync_all().map_err(|error| {
        invalid_vfx_error(
            "content_store.temp.sync",
            format!("failed to sync {}: {error}", temp_path.display()),
        )
    })?;
    drop(file);

    let persisted = fs::read(&temp_path).map_err(|error| {
        invalid_vfx_error(
            "content_store.temp.readback",
            format!("failed to read {}: {error}", temp_path.display()),
        )
    })?;
    if persisted != bytes {
        return invalid_vfx(
            "content_store.temp.readback",
            format!(
                "{} temp readback changed expected_bytes={} actual_bytes={}",
                temp_path.display(),
                bytes.len(),
                persisted.len()
            ),
        );
    }
    fs::rename(&temp_path, path).map_err(|error| {
        invalid_vfx_error(
            "content_store.rename",
            format!(
                "failed to promote {} to {}: {error}",
                temp_path.display(),
                path.display()
            ),
        )
    })
}

fn verify_existing_object(path: &Path, expected: &[u8], sha256: &str) -> Result<(), EngineError> {
    let bytes = fs::read(path).map_err(|error| {
        invalid_vfx_error(
            "content_store.existing.read",
            format!("failed to read existing {}: {error}", path.display()),
        )
    })?;
    if bytes != expected {
        return invalid_vfx(
            "content_store.existing.bytes",
            format!(
                "{} exists for sha256={sha256} but bytes do not match canonical effect JSON",
                path.display()
            ),
        );
    }
    Ok(())
}

fn validate_store_root(root: &Path) -> Result<(), EngineError> {
    if root.as_os_str().is_empty() {
        return invalid_vfx("content_store.root", "store root must be non-empty");
    }
    Ok(())
}

fn digest_sha256(digest: &str) -> Result<String, EngineError> {
    let Some(encoded) = digest.strip_prefix("sha256:") else {
        return invalid_vfx(
            "content_store.digest",
            format!("digest must use sha256:<64 lowercase hex>, got {digest}"),
        );
    };
    validate_sha256_hex(encoded)?;
    Ok(encoded.to_string())
}

fn validate_sha256_hex(value: &str) -> Result<(), EngineError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return invalid_vfx("content_store.sha256", "SHA-256 must be 64 lowercase hex");
    }
    Ok(())
}
