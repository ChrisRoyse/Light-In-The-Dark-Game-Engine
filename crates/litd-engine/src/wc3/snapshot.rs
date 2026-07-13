//! #850 -- save/load persistence: a single byte-framed `RuntimeSnapshot` that
//! bundles the deterministic sim (`FixedTickSim`), the WC3 group/player/order world
//! (`UnitGroupRuntime`), and the game-cache + hashtable stores, then encodes them
//! to bytes and reloads them to a byte-identical state.
//!
//! The save/load contract, proven by the #850 FSV: `encode` -> (persist) ->
//! `decode` reproduces every component's FNV-1a `state_hash` exactly. The sim is
//! reconstructed through `FixedTickSim::from_snapshot_parts_with_attacks`, which
//! restores the full determinism state (rng, next-body-id, attack digest/total),
//! so a reloaded save resumes lockstep-identically -- the WC3 game-cache guarantee.

use bincode::config;
use serde::{Deserialize, Serialize};

use super::{GameCache, Hashtable, UnitGroupRuntime, Wc3Error};
use crate::sim::{FixedTickSim, SimAttackEvent, SimBodyState, SimConfig};

/// 8-byte magic tag + schema version framing the snapshot payload so a truncated
/// or foreign blob fails loud at `decode` instead of silently mis-parsing.
const SNAPSHOT_MAGIC: &[u8; 8] = b"LITDWC3S";
const SNAPSHOT_VERSION: u32 = 1;

/// Reconstructable full state of a `FixedTickSim` (every field the sim's
/// `state_hash` folds), captured so a reload reproduces an identical hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimSnapshot {
    config: SimConfig,
    tick: u64,
    next_body_id: u32,
    rng_state: u64,
    bodies: Vec<SimBodyState>,
    attack_events: Vec<SimAttackEvent>,
    attack_events_digest: u64,
    attack_events_total: u64,
}

impl SimSnapshot {
    /// Capture the full deterministic state of a live sim.
    pub fn capture<const N: usize>(sim: &FixedTickSim<N>) -> Self {
        Self {
            config: sim.config(),
            tick: sim.tick(),
            next_body_id: sim.next_body_id(),
            rng_state: sim.rng_state(),
            bodies: sim.body_states().collect(),
            attack_events: sim.attack_events().collect(),
            attack_events_digest: sim.attack_events_digest(),
            attack_events_total: sim.attack_events_total(),
        }
    }

    /// Rebuild a live sim with a byte-identical `state_hash`.
    pub fn restore<const N: usize>(&self) -> Result<FixedTickSim<N>, Wc3Error> {
        FixedTickSim::<N>::from_snapshot_parts_with_attacks(
            self.config,
            self.tick,
            self.next_body_id,
            self.rng_state,
            &self.bodies,
            &self.attack_events,
            self.attack_events_digest,
            self.attack_events_total,
        )
        .map_err(|error| Wc3Error::SnapshotCorrupt {
            reason: format!("sim restore rejected snapshot parts: {error}"),
        })
    }
}

/// Snapshot provenance header (persisted with the payload for readback assertions).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotHeader {
    pub version: u32,
    /// Free-form save label (e.g. campaign chapter / quicksave slot).
    pub label: String,
    /// Composite FNV-1a fingerprint of the three sub-states at save time, so the
    /// reload can independently prove nothing drifted.
    pub composite_hash: u64,
}

/// The complete saved runtime: sim + WC3 group world + game-cache + hashtable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeSnapshot {
    pub header: SnapshotHeader,
    pub sim: SimSnapshot,
    pub groups: UnitGroupRuntime,
    pub cache: GameCache,
    pub hashtable: Hashtable,
}

impl RuntimeSnapshot {
    /// Assemble a snapshot from live runtime state.
    pub fn capture<const N: usize>(
        label: &str,
        sim: &FixedTickSim<N>,
        groups: &UnitGroupRuntime,
        cache: &GameCache,
        hashtable: &Hashtable,
    ) -> Self {
        let sim_snap = SimSnapshot::capture(sim);
        let composite_hash = composite_hash(sim.state_hash(), groups, cache, hashtable);
        Self {
            header: SnapshotHeader {
                version: SNAPSHOT_VERSION,
                label: label.to_string(),
                composite_hash,
            },
            sim: sim_snap,
            groups: groups.clone(),
            cache: cache.clone(),
            hashtable: hashtable.clone(),
        }
    }

    /// Serialize to a framed byte blob: `magic(8) || version(4 LE) || len(8 LE) ||
    /// bincode(payload)`.
    pub fn encode(&self) -> Result<Vec<u8>, Wc3Error> {
        let payload = bincode::serde::encode_to_vec(self, config::standard()).map_err(|error| {
            Wc3Error::SnapshotCorrupt {
                reason: format!("bincode encode failed: {error}"),
            }
        })?;
        let mut out = Vec::with_capacity(20 + payload.len());
        out.extend_from_slice(SNAPSHOT_MAGIC);
        out.extend_from_slice(&SNAPSHOT_VERSION.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        out.extend_from_slice(&payload);
        Ok(out)
    }

    /// Parse + validate a framed blob back into a snapshot. Fails loud on a bad
    /// magic, version, or truncated length.
    pub fn decode(bytes: &[u8]) -> Result<Self, Wc3Error> {
        if bytes.len() < 20 {
            return Err(Wc3Error::SnapshotCorrupt {
                reason: format!(
                    "blob is {} bytes, shorter than the 20-byte frame",
                    bytes.len()
                ),
            });
        }
        if &bytes[0..8] != SNAPSHOT_MAGIC {
            return Err(Wc3Error::SnapshotCorrupt {
                reason: "magic tag mismatch (not a LITDWC3S snapshot)".to_string(),
            });
        }
        let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        if version != SNAPSHOT_VERSION {
            return Err(Wc3Error::SnapshotCorrupt {
                reason: format!(
                    "unsupported snapshot version {version} (expected {SNAPSHOT_VERSION})"
                ),
            });
        }
        let len = u64::from_le_bytes(bytes[12..20].try_into().unwrap()) as usize;
        let payload = &bytes[20..];
        if payload.len() != len {
            return Err(Wc3Error::SnapshotCorrupt {
                reason: format!(
                    "payload is {} bytes but frame declares {len}",
                    payload.len()
                ),
            });
        }
        let (snapshot, consumed): (Self, usize) =
            bincode::serde::decode_from_slice(payload, config::standard()).map_err(|error| {
                Wc3Error::SnapshotCorrupt {
                    reason: format!("bincode decode failed: {error}"),
                }
            })?;
        if consumed != payload.len() {
            return Err(Wc3Error::SnapshotCorrupt {
                reason: format!(
                    "trailing bytes after payload ({consumed} of {})",
                    payload.len()
                ),
            });
        }
        Ok(snapshot)
    }

    /// Reload the sim to a live instance with the same `state_hash` it had at save.
    pub fn restore_sim<const N: usize>(&self) -> Result<FixedTickSim<N>, Wc3Error> {
        self.sim.restore()
    }

    /// Recompute the composite fingerprint from the (reloaded) sub-states and prove
    /// it matches the header. The heart of the #850 save/load verification.
    pub fn verify_composite<const N: usize>(&self) -> Result<u64, Wc3Error> {
        let sim = self.restore_sim::<N>()?;
        let actual = composite_hash(sim.state_hash(), &self.groups, &self.cache, &self.hashtable);
        if actual != self.header.composite_hash {
            return Err(Wc3Error::SaveLoadMismatch {
                what: "composite runtime state".to_string(),
                expected: self.header.composite_hash,
                actual,
            });
        }
        Ok(actual)
    }
}

/// Fold the three (or four, counting the sim) sub-state hashes into one composite
/// digest in a fixed order.
pub(crate) fn composite_hash(
    sim_hash: u64,
    groups: &UnitGroupRuntime,
    cache: &GameCache,
    hashtable: &Hashtable,
) -> u64 {
    use litd_hash::Fnv1a64;
    let mut hasher = Fnv1a64::new();
    hasher.update_u64_le(sim_hash);
    hasher.update_u64_le(groups.state_hash());
    hasher.update_u64_le(cache.state_hash());
    hasher.update_u64_le(hashtable.state_hash());
    hasher.finish()
}

#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod snapshot_tests;
