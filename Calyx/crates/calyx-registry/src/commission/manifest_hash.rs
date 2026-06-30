use std::fs;
use std::io::{BufReader, Read};
use std::path::Path;

use calyx_core::{CalyxError, Result};
use sha2::{Digest, Sha256};

use crate::frozen::LengthDelimitedSha256;

use super::manifest::VerifiedFile;

const CONFIG_INVALID: &str = "CALYX_LENS_CONFIG_INVALID";
const STREAM_HASH_BUFFER_BYTES: usize = 1024 * 1024;

pub(super) struct FileDigest {
    pub(super) sha256: String,
    pub(super) bytes: u64,
}

pub(super) fn plain_sha256_file(path: &Path) -> Result<FileDigest> {
    let file = fs::File::open(path).map_err(|err| {
        config_invalid(format!(
            "open lensforge artifact {} for hashing failed: {err}",
            path.display()
        ))
    })?;
    let metadata = file.metadata().map_err(|err| {
        config_invalid(format!(
            "stat lensforge artifact {} for hashing failed: {err}",
            path.display()
        ))
    })?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; STREAM_HASH_BUFFER_BYTES];
    loop {
        let read = reader.read(&mut buffer).map_err(|err| {
            config_invalid(format!(
                "read lensforge artifact {} while hashing failed: {err}",
                path.display()
            ))
        })?;
        if read == 0 {
            let digest: [u8; 32] = hasher.finalize().into();
            return Ok(FileDigest {
                sha256: hex_from_bytes(&digest),
                bytes: metadata.len(),
            });
        }
        hasher.update(&buffer[..read]);
    }
}

pub(super) fn artifact_set_sha256_hex(files: &[&VerifiedFile]) -> Result<String> {
    let mut contract = LengthDelimitedSha256::new();
    let mut buffer = vec![0_u8; STREAM_HASH_BUFFER_BYTES];
    for file in files {
        hash_verified_file_into(file, &mut contract, &mut buffer)?;
    }
    Ok(hex_from_bytes(&contract.finalize()))
}

fn hash_verified_file_into(
    file: &VerifiedFile,
    contract: &mut LengthDelimitedSha256,
    buffer: &mut [u8],
) -> Result<()> {
    let handle = fs::File::open(&file.path).map_err(|err| {
        config_invalid(format!(
            "open lensforge artifact {} for artifact_set hashing failed: {err}",
            file.path.display()
        ))
    })?;
    let metadata = handle.metadata().map_err(|err| {
        config_invalid(format!(
            "stat lensforge artifact {} for artifact_set hashing failed: {err}",
            file.path.display()
        ))
    })?;
    if metadata.len() != file.bytes {
        return Err(config_invalid(format!(
            "lensforge artifact {} byte count changed from {} to {} while hashing artifact_set",
            file.path.display(),
            file.bytes,
            metadata.len()
        )));
    }
    contract.begin_part(file.bytes);
    let mut plain = Sha256::new();
    let mut reader = BufReader::new(handle);
    loop {
        let read = reader.read(buffer).map_err(|err| {
            config_invalid(format!(
                "read lensforge artifact {} while hashing artifact_set failed: {err}",
                file.path.display()
            ))
        })?;
        if read == 0 {
            let digest: [u8; 32] = plain.finalize().into();
            let actual = hex_from_bytes(&digest);
            if !hex_eq(&actual, &file.sha256) {
                return Err(CalyxError::lens_frozen_violation(format!(
                    "lensforge artifact {} sha256 changed from {} to {} while hashing artifact_set",
                    file.path.display(),
                    file.sha256,
                    actual
                )));
            }
            return Ok(());
        }
        let chunk = &buffer[..read];
        plain.update(chunk);
        contract.update_chunk(chunk);
    }
}

pub(super) fn parse_hex_32(raw: &str) -> Result<[u8; 32]> {
    let value = raw.trim();
    if value.len() != 64 {
        return Err(config_invalid(format!(
            "expected 64 hex chars, got {}",
            value.len()
        )));
    }
    let mut out = [0u8; 32];
    for (idx, chunk) in value.as_bytes().chunks_exact(2).enumerate() {
        let text = std::str::from_utf8(chunk)
            .map_err(|err| config_invalid(format!("invalid hex utf8: {err}")))?;
        out[idx] = u8::from_str_radix(text, 16)
            .map_err(|err| config_invalid(format!("invalid hex digest: {err}")))?;
    }
    Ok(out)
}

fn hex_from_bytes(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(super) fn hex_eq(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right.trim())
}

fn config_invalid(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CONFIG_INVALID,
        message: message.into(),
        remediation: "fix the lensforge manifest or regenerated artifacts",
    }
}
