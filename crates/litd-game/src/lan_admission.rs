//! Fail-loud #85 identity verification before LAN lobby mutation.

use litd_engine::game_runtime::RuntimeDatasetsManifest;

use crate::{
    lan_error::LanError,
    lan_identity::LanHandshakeIdentity,
    lan_lobby::LanLobby,
    lan_lockstep::LockstepMatch,
    lan_protocol::{JoinHello, LAN_PROTOCOL_VERSION},
};

pub(crate) fn admit(
    host_identity: &LanHandshakeIdentity,
    manifest: &RuntimeDatasetsManifest,
    lobby: &mut LanLobby,
    hello: &JoinHello,
) -> Result<u8, LanError> {
    let expected_lockstep_hash = LockstepMatch::lockstep_handshake_hash(manifest)?;
    admit_exact(host_identity, expected_lockstep_hash, lobby, hello)
}

fn admit_exact(
    host_identity: &LanHandshakeIdentity,
    expected_lockstep_hash: u64,
    lobby: &mut LanLobby,
    hello: &JoinHello,
) -> Result<u8, LanError> {
    if hello.protocol_version != LAN_PROTOCOL_VERSION {
        return Err(LanError::ProtocolVersion {
            host: LAN_PROTOCOL_VERSION,
            joiner: hello.protocol_version,
        });
    }
    host_identity.verify_joiner(&hello.identity)?;
    if hello.lockstep_hash != expected_lockstep_hash {
        return Err(LanError::PackageMismatch {
            field: "lockstep_hash",
            host: format!("{expected_lockstep_hash:016x}"),
            joiner: format!("{:016x}", hello.lockstep_hash),
        });
    }
    lobby.seat_joiner(
        &hello.player_name,
        hello.requested_slot,
        hello.requested_faction,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lan_identity::{LanBuildIdentity, LanPackageIdentity};

    const SHA256_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const COMMIT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    #[test]
    fn package_mismatch_refuses_before_lobby_mutation() {
        let host = identity();
        let mut hello = hello(host.clone());
        hello.identity.package.package_bytes += 1;
        let mut lobby = LanLobby::new(2, "host", 0).expect("lobby");
        let before = lobby.snapshot();

        let error = admit_exact(&host, hello.lockstep_hash, &mut lobby, &hello).unwrap_err();

        assert!(matches!(
            error,
            LanError::PackageMismatch {
                field: "package_bytes",
                ..
            }
        ));
        assert_eq!(lobby.snapshot(), before);
    }

    #[test]
    fn old_protocol_refuses_typed_before_identity_or_lobby_mutation() {
        let host = identity();
        let mut hello = hello(LanHandshakeIdentity::default());
        hello.protocol_version = 1;
        let mut lobby = LanLobby::new(2, "host", 0).expect("lobby");
        let before = lobby.snapshot();

        let error = admit_exact(&host, hello.lockstep_hash, &mut lobby, &hello).unwrap_err();

        assert!(matches!(
            error,
            LanError::ProtocolVersion { host: 2, joiner: 1 }
        ));
        assert_eq!(lobby.snapshot(), before);
    }

    #[test]
    fn executable_mismatch_refuses_before_lobby_mutation() {
        let host = identity();
        let mut hello = hello(host.clone());
        hello.identity.build.executable_bytes += 1;
        let mut lobby = LanLobby::new(2, "host", 0).expect("lobby");
        let before = lobby.snapshot();

        let error = admit_exact(&host, hello.lockstep_hash, &mut lobby, &hello).unwrap_err();

        assert!(matches!(
            error,
            LanError::BuildMismatch {
                field: "executable_bytes",
                ..
            }
        ));
        assert_eq!(lobby.snapshot(), before);
    }

    #[test]
    fn exact_identity_and_lockstep_hash_seat_once() {
        let host = identity();
        let hello = hello(host.clone());
        let mut lobby = LanLobby::new(2, "host", 0).expect("lobby");

        let slot = admit_exact(&host, hello.lockstep_hash, &mut lobby, &hello).expect("admit");

        assert_eq!(slot, 1);
        assert_eq!(lobby.occupied_count(), 2);
    }

    fn hello(identity: LanHandshakeIdentity) -> JoinHello {
        JoinHello {
            protocol_version: LAN_PROTOCOL_VERSION,
            identity,
            lockstep_hash: 0x85,
            player_name: "joiner".to_string(),
            requested_slot: 1,
            requested_faction: 1,
        }
    }

    fn identity() -> LanHandshakeIdentity {
        LanHandshakeIdentity {
            package: LanPackageIdentity {
                package_sha256: SHA256_A.to_string(),
                package_bytes: 128,
                document_fingerprint: "document".to_string(),
                play_build_fingerprint: "play".to_string(),
                manifest_fingerprint: "manifest".to_string(),
                datasets_fingerprint: "datasets".to_string(),
                runtime_id: "litd.engine.runtime.v1".to_string(),
                lock_in_policy: "litd-runtime-only".to_string(),
                manifest_integrity_verified: true,
                runtime_lock_verified: true,
                playable_on_litd_runtime: true,
            },
            build: LanBuildIdentity {
                build_git_commit: COMMIT_A.to_string(),
                executable_sha256: SHA256_A.to_string(),
                executable_bytes: 1024,
            },
        }
    }
}
