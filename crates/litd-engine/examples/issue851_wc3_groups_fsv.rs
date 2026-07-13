//! Full State Verification for #851 -- WC3 unit/player groups + selection + order
//! systems. Headless (T2): builds a small RTS command scenario, drives the real
//! `UnitGroupRuntime`, writes a readback report to disk, reads it back, and proves
//! every documented invariant plus 3 edge cases (empty runtime, missing-group
//! error, player-slot ceiling error). No GPU/window needed.

use std::fs;

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    math::FixedVec3,
    sim::SimBodyId,
    wc3::{OrderKind, PlayerId, UnitGroupRuntime},
};

fn unit(i: u32) -> SimBodyId {
    SimBodyId::from_raw(i)
}

fn build_scenario() -> UnitGroupRuntime {
    let mut rt = UnitGroupRuntime::new();
    let red = PlayerId::new(0).unwrap();
    let blue = PlayerId::new(1).unwrap();
    rt.register_player(red);
    rt.register_player(blue);
    // Red owns units 0,1,2; blue owns 3,4.
    for u in [0, 1, 2] {
        rt.set_owner(unit(u), red);
    }
    for u in [3, 4] {
        rt.set_owner(unit(u), blue);
    }
    // Red boxes-selects 0 and 1 and moves them.
    rt.select_unit(red, unit(0), false);
    rt.select_unit(red, unit(1), true);
    rt.issue_selection_order(red, OrderKind::Move(FixedVec3::from_i32s(50, 0, 25)));
    // Red forms a control group of all its units and attacks a blue unit.
    let g = rt.create_group();
    rt.enum_units_of_player(g, red).unwrap();
    rt.issue_group_order(g, OrderKind::AttackUnit(unit(3)), red)
        .unwrap();
    rt
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue851_wc3_groups")?;
    let report_path = run.run_dir().join("wc3-groups-fsv.txt");

    let rt = build_scenario();
    let stats = rt.stats();

    // Independent re-derivation: same logical scenario, built in a different
    // insertion order, must land on the same order-independent state hash.
    let mut mirror = UnitGroupRuntime::new();
    let red = PlayerId::new(0).unwrap();
    let blue = PlayerId::new(1).unwrap();
    mirror.register_player(blue);
    mirror.register_player(red);
    mirror.set_owner(unit(3), blue);
    mirror.set_owner(unit(2), red);
    mirror.set_owner(unit(1), red);
    mirror.set_owner(unit(4), blue);
    mirror.set_owner(unit(0), red);
    mirror.select_unit(red, unit(1), false);
    mirror.select_unit(red, unit(0), true);
    mirror.issue_selection_order(red, OrderKind::Move(FixedVec3::from_i32s(50, 0, 25)));
    let g = mirror.create_group();
    mirror.enum_units_of_player(g, red).unwrap();
    mirror
        .issue_group_order(g, OrderKind::AttackUnit(unit(3)), red)
        .unwrap();
    let hashes_match = rt.state_hash() == mirror.state_hash();

    // Edge case 1: an empty runtime has a stable, non-panicking hash.
    let empty_hash = UnitGroupRuntime::new().state_hash();
    // Edge case 2: ordering a destroyed group errors loud.
    let mut e2 = UnitGroupRuntime::new();
    let dead = e2.create_group();
    e2.destroy_group(dead)?;
    let missing_code = e2
        .issue_group_order(dead, OrderKind::Stop, PlayerId::new(0)?)
        .map(|_| "UNEXPECTED_OK".to_string())
        .unwrap_or_else(|err| err.code().to_string());
    // Edge case 3: a player slot past the WC3 ceiling errors loud.
    let ceiling_code = PlayerId::new(28)
        .map(|_| "UNEXPECTED_OK")
        .unwrap_or_else(|e| e.code());

    let red_order = rt
        .order_of(unit(0))
        .map(|r| format!("{:?}", r.kind))
        .unwrap_or_default();
    let stats_report = format!(
        "player_count={}\n\
         group_count={}\n\
         ordered_units={}\n\
         total_group_members={}\n\
         total_selected={}\n\
         red_owned={}\n\
         red_unit0_order={}\n\
         mirror_hash_matches={}\n\
         empty_hash=0x{:016x}\n\
         missing_group_code={}\n\
         player_ceiling_code={}\n\
         scenario_state_hash=0x{:016x}\n",
        stats.player_count,
        stats.group_count,
        stats.ordered_units,
        stats.total_group_members,
        stats.total_selected,
        rt.owned_units(red).len(),
        red_order,
        hashes_match,
        empty_hash,
        missing_code,
        ceiling_code,
        rt.state_hash(),
    );
    fs::write(&report_path, &stats_report)?;
    let persisted = fs::read_to_string(&report_path)?;
    if persisted != stats_report {
        return Err("wc3 groups FSV report changed after physical write".into());
    }
    println!("{persisted}");

    for expected in [
        "player_count=2",
        "group_count=1",
        "ordered_units=3", // 2 selected moved + then all 3 re-ordered to attack
        "total_group_members=3",
        "total_selected=2",
        "red_owned=3",
        "red_unit0_order=AttackUnit(SimBodyId(3))",
        "mirror_hash_matches=true",
        "missing_group_code=LITD-WC3-GROUP-MISSING",
        "player_ceiling_code=LITD-WC3-INVALID-CONFIG",
    ] {
        if !persisted.lines().any(|l| l.trim() == expected) {
            return Err(format!("wc3 groups FSV readback missing {expected:?}").into());
        }
    }
    println!("issue851 wc3 groups FSV wrote {}", report_path.display());
    Ok(())
}
