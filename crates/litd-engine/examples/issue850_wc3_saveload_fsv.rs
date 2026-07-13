//! Full State Verification for #850 -- WC3 save/load persistence (game-cache /
//! hashtable equivalent). Headless (T2): builds a live runtime (deterministic sim
//! plus WC3 group world, game-cache, and hashtable), SAVES it to a real on-disk
//! blob, RELOADS it from those bytes, and proves the reloaded sim state hash is
//! identical, then proves the reloaded sim resumes lockstep-identically. Plus 3
//! edge cases (empty world, corrupt magic, truncated blob).

use std::fs;

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    math::FixedVec3,
    sim::{FixedTickSim, SimConfig},
    wc3::{
        CacheValue, GameCache, Hashtable, OrderKind, PlayerId, RuntimeSnapshot, UnitGroupRuntime,
    },
};

const N: usize = 16;

fn build_world() -> (FixedTickSim<N>, UnitGroupRuntime, GameCache, Hashtable) {
    let mut sim = FixedTickSim::<N>::new(SimConfig::new(30).unwrap(), 0xC0FFEE).unwrap();
    let a = sim
        .spawn_body(
            FixedVec3::from_i32s(2, 0, 2),
            FixedVec3::from_i32s(1, 0, 0),
            FixedVec3::ZERO,
        )
        .unwrap();
    let b = sim
        .spawn_body(
            FixedVec3::from_i32s(-3, 0, 1),
            FixedVec3::ZERO,
            FixedVec3::ZERO,
        )
        .unwrap();
    let tick = sim.tick();
    sim.record_attack_at(tick, a, b, 1_i64 << 32).unwrap();
    sim.run_ticks(20).unwrap();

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
    cache.store_string("campaign", "hero_name", "Uther");
    cache.store_boolean("campaign", "cleared", false);
    let mut hashtable = Hashtable::new();
    hashtable.save_integer(1, 100, 777);
    hashtable.save(2, 0, CacheValue::Handle(0xDEAD_BEEF));

    (sim, groups, cache, hashtable)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue850_wc3_saveload")?;
    let save_path = run.run_dir().join("quicksave.litdsave");
    let report_path = run.run_dir().join("wc3-saveload-fsv.txt");

    let (mut sim, groups, cache, hashtable) = build_world();
    let sim_hash_before = sim.state_hash();
    let composite_before =
        RuntimeSnapshot::capture("quicksave-1", &sim, &groups, &cache, &hashtable)
            .header
            .composite_hash;

    // SAVE: encode to bytes and persist to a real file.
    let snapshot = RuntimeSnapshot::capture("quicksave-1", &sim, &groups, &cache, &hashtable);
    let bytes = snapshot.encode()?;
    fs::write(&save_path, &bytes)?;

    // RELOAD: read the file back independently and decode.
    let disk_bytes = fs::read(&save_path)?;
    let reloaded = RuntimeSnapshot::decode(&disk_bytes)?;
    let sim_after = reloaded.restore_sim::<N>()?;
    let sim_hash_after = sim_after.state_hash();

    // Independent composite verification of the whole reloaded state.
    let composite_after = reloaded.verify_composite::<N>()?;

    // Prove lockstep resume: advance both the original and the reloaded sim the
    // same number of ticks; their hashes must stay identical.
    let mut reloaded_sim = reloaded.restore_sim::<N>()?;
    sim.run_ticks(40)?;
    reloaded_sim.run_ticks(40)?;
    let lockstep_match = sim.state_hash() == reloaded_sim.state_hash();

    // Edge 1: empty world round-trips.
    let empty_sim = FixedTickSim::<N>::new(SimConfig::new(60).unwrap(), 1).unwrap();
    let empty_snap = RuntimeSnapshot::capture(
        "empty",
        &empty_sim,
        &UnitGroupRuntime::new(),
        &GameCache::new(),
        &Hashtable::new(),
    );
    let empty_ok = RuntimeSnapshot::decode(&empty_snap.encode()?)?
        .verify_composite::<N>()
        .is_ok();
    // Edge 2: corrupt magic fails loud.
    let mut corrupt = bytes.clone();
    corrupt[1] = b'X';
    let corrupt_code = RuntimeSnapshot::decode(&corrupt)
        .map(|_| "UNEXPECTED_OK".to_string())
        .unwrap_or_else(|e| e.code().to_string());
    // Edge 3: truncated blob fails loud.
    let truncated_code = RuntimeSnapshot::decode(&bytes[..bytes.len() - 7])
        .map(|_| "UNEXPECTED_OK".to_string())
        .unwrap_or_else(|e| e.code().to_string());

    let report = format!(
        "save_bytes={}\n\
         sim_hash_before=0x{:016x}\n\
         sim_hash_after=0x{:016x}\n\
         sim_hash_identical={}\n\
         composite_before=0x{:016x}\n\
         composite_after=0x{:016x}\n\
         composite_identical={}\n\
         lockstep_resume_match={}\n\
         reloaded_label={}\n\
         empty_world_ok={}\n\
         corrupt_magic_code={}\n\
         truncated_code={}\n",
        disk_bytes.len(),
        sim_hash_before,
        sim_hash_after,
        sim_hash_before == sim_hash_after,
        composite_before,
        composite_after,
        composite_before == composite_after,
        lockstep_match,
        reloaded.header.label,
        empty_ok,
        corrupt_code,
        truncated_code,
    );
    fs::write(&report_path, &report)?;
    let persisted = fs::read_to_string(&report_path)?;
    if persisted != report {
        return Err("wc3 save/load FSV report changed after physical write".into());
    }
    println!("{persisted}");

    for expected in [
        "sim_hash_identical=true",
        "composite_identical=true",
        "lockstep_resume_match=true",
        "reloaded_label=quicksave-1",
        "empty_world_ok=true",
        "corrupt_magic_code=LITD-WC3-SNAPSHOT-CORRUPT",
        "truncated_code=LITD-WC3-SNAPSHOT-CORRUPT",
    ] {
        if !persisted.lines().any(|l| l.trim() == expected) {
            return Err(format!("wc3 save/load FSV readback missing {expected:?}").into());
        }
    }
    println!("issue850 wc3 save/load FSV wrote {}", report_path.display());
    Ok(())
}
