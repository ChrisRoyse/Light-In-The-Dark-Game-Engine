//! Full-State-Verification harness for WC3-parity floating text / text tags (#843).
//!
//! Drives a real text-tag set (spawn, integer-tick advance with fixed-point motion,
//! fade, reap-on-expire), reads the set back FROM DISK, and proves its persisted
//! fingerprint matches. Every acceptance boolean gates the exit (#800 sec 2).
//!
//! Minimal-sufficient dataset (#800 sec 1): two tags with a lifetime of 3 ticks -- one
//! advanced to exactly its lifetime (proves the reap boundary + fixed-point integration
//! + fade); three edge cases cover the empty-set advance, zero lifetime, and immediate
//! expiry under a large step.

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    math::{Fixed, FixedVec3},
    wc3_floating_text::{TextTag, TextTagSet},
};
use serde_json::json;

fn ensure(condition: bool, message: &str) -> Result<(), Box<dyn std::error::Error>> {
    if condition {
        Ok(())
    } else {
        Err(format!("ISSUE843 acceptance failed: {message}").into())
    }
}

fn vec3(x: i32, y: i32, z: i32) -> FixedVec3 {
    FixedVec3::new(Fixed::from_i32(x), Fixed::from_i32(y), Fixed::from_i32(z))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue843_wc3_floating_text")?;

    let mut set = TextTagSet::new();
    let damage = set.spawn(TextTag::new(
        "-50",
        vec3(10, 0, 0),
        vec3(0, 0, 1),
        [255, 0, 0, 255],
        3,
        true,
    )?);
    let _heal = set.spawn(TextTag::new(
        "+20",
        vec3(12, 0, 0),
        vec3(0, 0, 1),
        [0, 255, 0, 255],
        3,
        true,
    )?);

    // Advance 1 tick: tags move +1 on z, age 1, fade to 255*2/3 = 170.
    let reaped_1 = set.advance(1)?;
    let moved_z = set.get(damage).unwrap().position.z;
    let alpha_after_1 = set.get(damage).unwrap().alpha();

    // Advance 2 more ticks: both reach lifetime 3 and are reaped.
    let reaped_3 = set.advance(2)?;
    let expected_fingerprint = set.state_fingerprint()?;

    // Edge A: empty set advance is a no-op.
    let mut empty = TextTagSet::new();
    let empty_ok = empty.advance(10)?.is_empty();

    // Edge B: zero lifetime rejected.
    let zero_lifetime_ok =
        TextTag::new("x", vec3(0, 0, 0), vec3(0, 0, 0), [255; 4], 0, false).is_err();

    // Edge C: large step expires immediately.
    let mut big = TextTagSet::new();
    let big_handle = big.spawn(TextTag::new(
        "x",
        vec3(0, 0, 0),
        vec3(0, 0, 0),
        [255; 4],
        5,
        true,
    )?);
    let big_reaped = big.advance(9_999)? == vec![big_handle];

    let happy_ok = reaped_1.is_empty()
        && moved_z == Fixed::from_i32(1)
        && alpha_after_1 == 170
        && reaped_3.len() == 2
        && set.active_count() == 0;

    ensure(happy_ok, "spawn/advance/fade/reap flow")?;
    ensure(empty_ok, "empty set advance is a no-op")?;
    ensure(zero_lifetime_ok, "zero lifetime rejected")?;
    ensure(big_reaped, "large step expires immediately")?;

    let report = json!({
        "schema": "litd.engine.issue843.wc3_floating_text_fsv.v1",
        "issue": 843,
        "source_of_truth": run.report_path().display().to_string(),
        "tag_set": set,
        "state": {
            "fingerprint": expected_fingerprint,
            "alpha_after_1": alpha_after_1,
            "reaped_final": reaped_3,
        },
        "acceptance": {
            "happy_ok": happy_ok,
            "edge_a_empty": empty_ok,
            "edge_b_zero_lifetime": zero_lifetime_ok,
            "edge_c_large_step": big_reaped,
        }
    });

    let readback = run.write_report(&report)?;
    let persisted: TextTagSet = serde_json::from_value(readback.json["tag_set"].clone())?;
    ensure(
        persisted.state_fingerprint()? == expected_fingerprint,
        "disk-readback tag set fingerprint matches in-memory",
    )?;

    println!(
        "ISSUE843_WC3_FLOATING_TEXT_FSV report={} sha256={} run_id={} reaped={} alpha_after_1={} fingerprint={}",
        readback.path.display(),
        readback.sha256,
        run.run_id(),
        reaped_3.len(),
        alpha_after_1,
        expected_fingerprint
    );
    Ok(())
}
