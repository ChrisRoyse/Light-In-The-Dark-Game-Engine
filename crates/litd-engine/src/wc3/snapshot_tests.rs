//! Unit tests for #850 save/load round-trip (identical state hash proof).

use super::*;
use crate::{
    math::FixedVec3,
    sim::{FixedTickSim, SimConfig},
    wc3::{CacheValue, GameCache, Hashtable, OrderKind, PlayerId, UnitGroupRuntime},
};

const N: usize = 8;

fn build_world() -> (FixedTickSim<N>, UnitGroupRuntime, GameCache, Hashtable) {
    let mut sim = FixedTickSim::<N>::new(SimConfig::new(30).unwrap(), 0x1234).unwrap();
    let a = sim
        .spawn_body(
            FixedVec3::from_i32s(1, 2, 3),
            FixedVec3::from_i32s(1, 0, 0),
            FixedVec3::ZERO,
        )
        .unwrap();
    let b = sim
        .spawn_body(
            FixedVec3::from_i32s(-4, 0, 0),
            FixedVec3::ZERO,
            FixedVec3::ZERO,
        )
        .unwrap();
    sim.run_ticks(10).unwrap();

    let mut groups = UnitGroupRuntime::new();
    let p = PlayerId::new(0).unwrap();
    groups.register_player(p);
    groups.set_owner(a, p);
    groups.set_owner(b, p);
    let g = groups.create_group();
    groups.group_add_unit(g, a).unwrap();
    groups.group_add_unit(g, b).unwrap();
    groups.select_unit(p, a, false);
    groups.issue_order(a, OrderKind::Move(FixedVec3::from_i32s(9, 9, 0)), p);

    let mut cache = GameCache::new();
    cache.store_integer("campaign", "chapter", 3);
    cache.store_string("campaign", "hero", "Uther");
    let mut hashtable = Hashtable::new();
    hashtable.save_integer(1, 100, 777);
    hashtable.save(2, 0, CacheValue::Boolean(true));

    (sim, groups, cache, hashtable)
}

#[test]
fn save_reload_reproduces_identical_state_hash() {
    let (sim, groups, cache, hashtable) = build_world();
    let sim_hash_before = sim.state_hash();
    let groups_hash_before = groups.state_hash();
    let cache_hash_before = cache.state_hash();
    let ht_hash_before = hashtable.state_hash();

    let snap = RuntimeSnapshot::capture("quicksave-1", &sim, &groups, &cache, &hashtable);
    let bytes = snap.encode().unwrap();

    // Independent reload from the bytes (as if from disk).
    let reloaded = RuntimeSnapshot::decode(&bytes).unwrap();
    let sim_after = reloaded.restore_sim::<N>().unwrap();

    assert_eq!(sim_after.state_hash(), sim_hash_before, "sim hash drifted");
    assert_eq!(reloaded.groups.state_hash(), groups_hash_before);
    assert_eq!(reloaded.cache.state_hash(), cache_hash_before);
    assert_eq!(reloaded.hashtable.state_hash(), ht_hash_before);

    // The composite fingerprint independently verifies the whole reload.
    let composite = reloaded.verify_composite::<N>().unwrap();
    assert_eq!(composite, snap.header.composite_hash);
    assert_eq!(reloaded.header.label, "quicksave-1");
}

#[test]
fn reloaded_sim_resumes_lockstep_identically() {
    let (mut sim, groups, cache, hashtable) = build_world();
    let snap = RuntimeSnapshot::capture("s", &sim, &groups, &cache, &hashtable);
    let bytes = snap.encode().unwrap();
    let mut reloaded = RuntimeSnapshot::decode(&bytes)
        .unwrap()
        .restore_sim::<N>()
        .unwrap();
    // Run both forward the same number of ticks: they must stay identical.
    sim.run_ticks(25).unwrap();
    reloaded.run_ticks(25).unwrap();
    assert_eq!(sim.state_hash(), reloaded.state_hash());
}

#[test]
fn empty_world_roundtrips() {
    let sim = FixedTickSim::<N>::new(SimConfig::new(60).unwrap(), 7).unwrap();
    let groups = UnitGroupRuntime::new();
    let cache = GameCache::new();
    let hashtable = Hashtable::new();
    let snap = RuntimeSnapshot::capture("empty", &sim, &groups, &cache, &hashtable);
    let bytes = snap.encode().unwrap();
    let reloaded = RuntimeSnapshot::decode(&bytes).unwrap();
    assert_eq!(
        reloaded.verify_composite::<N>().unwrap(),
        snap.header.composite_hash
    );
}

#[test]
fn corrupt_magic_fails_loud() {
    let (sim, groups, cache, hashtable) = build_world();
    let mut bytes = RuntimeSnapshot::capture("s", &sim, &groups, &cache, &hashtable)
        .encode()
        .unwrap();
    bytes[0] = b'X';
    assert_eq!(
        RuntimeSnapshot::decode(&bytes).unwrap_err().code(),
        "LITD-WC3-SNAPSHOT-CORRUPT"
    );
}

#[test]
fn truncated_blob_fails_loud() {
    let (sim, groups, cache, hashtable) = build_world();
    let bytes = RuntimeSnapshot::capture("s", &sim, &groups, &cache, &hashtable)
        .encode()
        .unwrap();
    let truncated = &bytes[..bytes.len() - 5];
    assert_eq!(
        RuntimeSnapshot::decode(truncated).unwrap_err().code(),
        "LITD-WC3-SNAPSHOT-CORRUPT"
    );
    // A blob shorter than the frame header also fails.
    assert_eq!(
        RuntimeSnapshot::decode(b"tiny").unwrap_err().code(),
        "LITD-WC3-SNAPSHOT-CORRUPT"
    );
}

#[test]
fn tampered_composite_hash_is_detected() {
    let (sim, groups, cache, hashtable) = build_world();
    let mut snap = RuntimeSnapshot::capture("s", &sim, &groups, &cache, &hashtable);
    snap.header.composite_hash ^= 0xFFFF; // simulate silent corruption
    let err = snap.verify_composite::<N>().unwrap_err();
    assert_eq!(err.code(), "LITD-WC3-SAVE-LOAD-MISMATCH");
}
