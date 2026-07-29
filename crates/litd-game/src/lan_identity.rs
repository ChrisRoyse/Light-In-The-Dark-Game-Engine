//! Exact package and executable identity for the #85 LAN join handshake.

use std::{env, fs};

use litd_engine::game_package::RuntimePackageReadback;
use litd_hash::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::lan_error::LanError;

const BUILD_GIT_COMMIT: &str = env!("LITD_BUILD_GIT_COMMIT");

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanPackageIdentity {
    pub package_sha256: String,
    pub package_bytes: u64,
    pub document_fingerprint: String,
    pub play_build_fingerprint: String,
    pub manifest_fingerprint: String,
    pub datasets_fingerprint: String,
    pub runtime_id: String,
    pub lock_in_policy: String,
    pub manifest_integrity_verified: bool,
    pub runtime_lock_verified: bool,
    pub playable_on_litd_runtime: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanBuildIdentity {
    pub build_git_commit: String,
    pub executable_sha256: String,
    pub executable_bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanHandshakeIdentity {
    pub package: LanPackageIdentity,
    pub build: LanBuildIdentity,
}

impl LanHandshakeIdentity {
    pub fn current(package: &RuntimePackageReadback) -> Result<Self, LanError> {
        Ok(Self {
            package: LanPackageIdentity::from_readback(package)?,
            build: LanBuildIdentity::current()?,
        })
    }

    pub fn verify_joiner(&self, joiner: &Self) -> Result<(), LanError> {
        self.package.validate()?;
        joiner.package.validate()?;
        self.build.validate()?;
        joiner.build.validate()?;
        verify_package(&self.package, &joiner.package)?;
        verify_build(&self.build, &joiner.build)
    }
}

impl LanPackageIdentity {
    fn from_readback(package: &RuntimePackageReadback) -> Result<Self, LanError> {
        require_sha256("package_sha256", &package.package_sha256)?;
        if package.package_bytes == 0 {
            return Err(identity_invalid(
                "package_bytes",
                "validated package byte length is zero",
            ));
        }
        for (field, value) in [
            (
                "document_fingerprint",
                package.document_fingerprint.as_str(),
            ),
            (
                "play_build_fingerprint",
                package.play_build_fingerprint.as_str(),
            ),
            (
                "manifest_fingerprint",
                package.manifest_fingerprint.as_str(),
            ),
        ] {
            require_nonempty(field, value)?;
        }
        if !package.manifest_integrity_verified
            || !package.runtime_lock_verified
            || !package.playable_on_litd_runtime
        {
            return Err(identity_invalid(
                "package_verification",
                "manifest integrity, runtime lock, and runtime playability must all be verified",
            ));
        }
        let runtime = package.runtime.as_ref().ok_or_else(|| {
            identity_invalid(
                "datasets_fingerprint",
                "package carries no validated runtime datasets",
            )
        })?;
        require_nonempty("datasets_fingerprint", &runtime.datasets_fingerprint)?;
        let identity = Self {
            package_sha256: package.package_sha256.clone(),
            package_bytes: u64::try_from(package.package_bytes).map_err(|_| {
                identity_invalid("package_bytes", "package byte length exceeds u64")
            })?,
            document_fingerprint: package.document_fingerprint.clone(),
            play_build_fingerprint: package.play_build_fingerprint.clone(),
            manifest_fingerprint: package.manifest_fingerprint.clone(),
            datasets_fingerprint: runtime.datasets_fingerprint.clone(),
            runtime_id: package.runtime_id.clone(),
            lock_in_policy: package.lock_in_policy.clone(),
            manifest_integrity_verified: package.manifest_integrity_verified,
            runtime_lock_verified: package.runtime_lock_verified,
            playable_on_litd_runtime: package.playable_on_litd_runtime,
        };
        identity.validate()?;
        Ok(identity)
    }

    fn validate(&self) -> Result<(), LanError> {
        require_sha256("package_sha256", &self.package_sha256)?;
        if self.package_bytes == 0 {
            return Err(identity_invalid(
                "package_bytes",
                "validated package byte length is zero",
            ));
        }
        for (field, value) in [
            ("document_fingerprint", self.document_fingerprint.as_str()),
            (
                "play_build_fingerprint",
                self.play_build_fingerprint.as_str(),
            ),
            ("manifest_fingerprint", self.manifest_fingerprint.as_str()),
            ("datasets_fingerprint", self.datasets_fingerprint.as_str()),
            ("runtime_id", self.runtime_id.as_str()),
            ("lock_in_policy", self.lock_in_policy.as_str()),
        ] {
            require_nonempty(field, value)?;
        }
        if !self.manifest_integrity_verified
            || !self.runtime_lock_verified
            || !self.playable_on_litd_runtime
        {
            return Err(identity_invalid(
                "package_verification",
                "manifest integrity, runtime lock, and runtime playability must all be verified",
            ));
        }
        Ok(())
    }
}

impl LanBuildIdentity {
    fn current() -> Result<Self, LanError> {
        if !is_sha1(BUILD_GIT_COMMIT) {
            return Err(identity_invalid(
                "build_git_commit",
                format!("embedded commit '{BUILD_GIT_COMMIT}' is not a full SHA-1"),
            ));
        }
        let path = env::current_exe().map_err(|error| {
            identity_invalid(
                "executable_path",
                format!("failed to resolve current executable: {error}"),
            )
        })?;
        let bytes = fs::read(&path).map_err(|error| {
            identity_invalid(
                "executable_bytes",
                format!("failed to read {}: {error}", path.display()),
            )
        })?;
        Self::from_bytes(BUILD_GIT_COMMIT, &bytes)
    }

    fn from_bytes(build_git_commit: &str, bytes: &[u8]) -> Result<Self, LanError> {
        if !is_sha1(build_git_commit) {
            return Err(identity_invalid(
                "build_git_commit",
                "build commit must be a full 40-character SHA-1",
            ));
        }
        if bytes.is_empty() {
            return Err(identity_invalid(
                "executable_bytes",
                "current executable is empty",
            ));
        }
        let identity = Self {
            build_git_commit: build_git_commit.to_ascii_lowercase(),
            executable_sha256: sha256_hex(bytes),
            executable_bytes: u64::try_from(bytes.len()).map_err(|_| {
                identity_invalid("executable_bytes", "executable byte length exceeds u64")
            })?,
        };
        identity.validate()?;
        Ok(identity)
    }

    fn validate(&self) -> Result<(), LanError> {
        if !is_sha1(&self.build_git_commit) {
            return Err(identity_invalid(
                "build_git_commit",
                "build commit must be a full 40-character SHA-1",
            ));
        }
        require_sha256("executable_sha256", &self.executable_sha256)?;
        if self.executable_bytes == 0 {
            return Err(identity_invalid(
                "executable_bytes",
                "current executable is empty",
            ));
        }
        Ok(())
    }
}

fn verify_package(host: &LanPackageIdentity, joiner: &LanPackageIdentity) -> Result<(), LanError> {
    compare_package(
        "package_sha256",
        &host.package_sha256,
        &joiner.package_sha256,
    )?;
    compare_package("package_bytes", host.package_bytes, joiner.package_bytes)?;
    compare_package(
        "document_fingerprint",
        &host.document_fingerprint,
        &joiner.document_fingerprint,
    )?;
    compare_package(
        "play_build_fingerprint",
        &host.play_build_fingerprint,
        &joiner.play_build_fingerprint,
    )?;
    compare_package(
        "manifest_fingerprint",
        &host.manifest_fingerprint,
        &joiner.manifest_fingerprint,
    )?;
    compare_package(
        "datasets_fingerprint",
        &host.datasets_fingerprint,
        &joiner.datasets_fingerprint,
    )?;
    compare_package("runtime_id", &host.runtime_id, &joiner.runtime_id)?;
    compare_package(
        "lock_in_policy",
        &host.lock_in_policy,
        &joiner.lock_in_policy,
    )?;
    compare_package(
        "manifest_integrity_verified",
        host.manifest_integrity_verified,
        joiner.manifest_integrity_verified,
    )?;
    compare_package(
        "runtime_lock_verified",
        host.runtime_lock_verified,
        joiner.runtime_lock_verified,
    )?;
    compare_package(
        "playable_on_litd_runtime",
        host.playable_on_litd_runtime,
        joiner.playable_on_litd_runtime,
    )
}

fn verify_build(host: &LanBuildIdentity, joiner: &LanBuildIdentity) -> Result<(), LanError> {
    compare_build(
        "build_git_commit",
        &host.build_git_commit,
        &joiner.build_git_commit,
    )?;
    compare_build(
        "executable_sha256",
        &host.executable_sha256,
        &joiner.executable_sha256,
    )?;
    compare_build(
        "executable_bytes",
        host.executable_bytes,
        joiner.executable_bytes,
    )
}

fn compare_package<T>(field: &'static str, host: T, joiner: T) -> Result<(), LanError>
where
    T: ToString + PartialEq,
{
    if host != joiner {
        return Err(LanError::PackageMismatch {
            field,
            host: host.to_string(),
            joiner: joiner.to_string(),
        });
    }
    Ok(())
}

fn compare_build<T>(field: &'static str, host: T, joiner: T) -> Result<(), LanError>
where
    T: ToString + PartialEq,
{
    if host != joiner {
        return Err(LanError::BuildMismatch {
            field,
            host: host.to_string(),
            joiner: joiner.to_string(),
        });
    }
    Ok(())
}

fn require_sha256(field: &'static str, value: &str) -> Result<(), LanError> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(identity_invalid(
            field,
            "value must be a 64-character SHA-256",
        ));
    }
    Ok(())
}

fn require_nonempty(field: &'static str, value: &str) -> Result<(), LanError> {
    if value.trim().is_empty() {
        return Err(identity_invalid(field, "value must not be empty"));
    }
    Ok(())
}

fn is_sha1(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn identity_invalid(field: &'static str, reason: impl Into<String>) -> LanError {
    LanError::IdentityInvalid {
        field,
        reason: reason.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
    const SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    #[test]
    fn executable_identity_is_deterministic_and_byte_exact() {
        let first = LanBuildIdentity::from_bytes(COMMIT, b"binary-a").expect("first");
        let same = LanBuildIdentity::from_bytes(COMMIT, b"binary-a").expect("same");
        let different = LanBuildIdentity::from_bytes(COMMIT, b"binary-b").expect("different");

        assert_eq!(first, same);
        assert_ne!(first.executable_sha256, different.executable_sha256);
        assert_eq!(first.executable_bytes, 8);
    }

    #[test]
    fn build_mismatch_is_typed_by_first_exact_field() {
        let host = LanBuildIdentity::from_bytes(COMMIT, b"same").expect("host");
        let mut joiner = host.clone();
        joiner.build_git_commit = "ffffffffffffffffffffffffffffffffffffffff".to_string();

        let error = verify_build(&host, &joiner).unwrap_err();

        assert!(matches!(
            error,
            LanError::BuildMismatch {
                field: "build_git_commit",
                ..
            }
        ));
        assert_eq!(error.code(), "LITD_LAN_BUILD_MISMATCH");
    }

    #[test]
    fn invalid_embedded_identity_is_typed() {
        let error = LanBuildIdentity::from_bytes("short", b"binary").unwrap_err();
        assert!(matches!(
            error,
            LanError::IdentityInvalid {
                field: "build_git_commit",
                ..
            }
        ));
    }

    #[test]
    fn package_lock_must_be_verified() {
        let mut identity = package_identity();
        identity.runtime_lock_verified = false;

        let error = identity.validate().unwrap_err();

        assert!(matches!(
            error,
            LanError::IdentityInvalid {
                field: "package_verification",
                ..
            }
        ));
    }

    #[test]
    fn package_byte_mismatch_is_typed_and_deterministic() {
        let host = package_identity();
        let mut joiner = host.clone();
        joiner.package_bytes += 1;

        let first = verify_package(&host, &joiner).unwrap_err();
        let second = verify_package(&host, &joiner).unwrap_err();

        assert!(matches!(
            first,
            LanError::PackageMismatch {
                field: "package_bytes",
                ..
            }
        ));
        assert_eq!(first.to_string(), second.to_string());
    }

    fn package_identity() -> LanPackageIdentity {
        LanPackageIdentity {
            package_sha256: SHA256.to_string(),
            package_bytes: 128,
            document_fingerprint: "document".to_string(),
            play_build_fingerprint: "play-build".to_string(),
            manifest_fingerprint: "manifest".to_string(),
            datasets_fingerprint: "datasets".to_string(),
            runtime_id: "litd.engine.runtime.v1".to_string(),
            lock_in_policy: "litd-runtime-only".to_string(),
            manifest_integrity_verified: true,
            runtime_lock_verified: true,
            playable_on_litd_runtime: true,
        }
    }
}
