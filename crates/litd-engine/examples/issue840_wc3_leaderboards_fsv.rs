//! Full-State-Verification harness for WC3-parity leaderboards + multiboards (#840).
//!
//! Drives a real leaderboard (with a value tie) and a fixed-width multiboard, reads both
//! back FROM DISK, and proves their persisted fingerprints match. Every acceptance
//! boolean gates the exit (#800 sec 2).
//!
//! Minimal-sufficient dataset (#800 sec 1): three leaderboard rows including a tie
//! (proves the deterministic rank + label tiebreak) and a 2x2 multiboard (proves grid
//! shape + cell writes); three edge cases cover the empty board, a width mismatch, and
//! an out-of-bounds cell write.

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    wc3_leaderboards::{Leaderboard, Multiboard, MultiboardCell},
};
use serde_json::json;

fn ensure(condition: bool, message: &str) -> Result<(), Box<dyn std::error::Error>> {
    if condition {
        Ok(())
    } else {
        Err(format!("ISSUE840 acceptance failed: {message}").into())
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue840_wc3_leaderboards")?;

    let mut board = Leaderboard::new("Kills");
    board.set_value("Bob", 5)?;
    board.set_value("Ann", 10)?;
    board.set_value("Cid", 10)?; // tie with Ann -> label tiebreak
    let ranked = board.ranked();
    let board_fingerprint = board.state_fingerprint()?;

    let mut multiboard = Multiboard::new("Players", 2)?;
    multiboard.push_row(vec![
        MultiboardCell::text("Name"),
        MultiboardCell::text("Gold"),
    ])?;
    multiboard.push_row(vec![
        MultiboardCell::text("Ann"),
        MultiboardCell::stat("gold", 0),
    ])?;
    multiboard.set_cell(1, 1, MultiboardCell::stat("gold", 750))?;
    let multiboard_fingerprint = multiboard.state_fingerprint()?;

    // Edge A: empty leaderboard ranks empty.
    let empty_ok = Leaderboard::new("Empty").ranked().is_empty();

    // Edge B: multiboard rejects a wrong-width row.
    let mut bad = Multiboard::new("x", 2)?;
    let width_rejected = bad
        .push_row(vec![MultiboardCell::text("only one")])
        .is_err();

    // Edge C: out-of-bounds cell write errors.
    let oob_rejected = multiboard
        .set_cell(9, 0, MultiboardCell::text("x"))
        .is_err()
        && multiboard
            .set_cell(0, 9, MultiboardCell::text("x"))
            .is_err();

    let happy_ok = ranked[0].label == "Ann"
        && ranked[0].rank == 1
        && ranked[1].label == "Cid"
        && ranked[2].label == "Bob"
        && multiboard.get(1, 1).unwrap().value == Some(750);

    ensure(happy_ok, "leaderboard ranking + multiboard cell writes")?;
    ensure(empty_ok, "empty leaderboard ranks empty")?;
    ensure(width_rejected, "multiboard rejects wrong-width row")?;
    ensure(oob_rejected, "multiboard rejects out-of-bounds cell writes")?;

    let report = json!({
        "schema": "litd.engine.issue840.wc3_leaderboards_fsv.v1",
        "issue": 840,
        "source_of_truth": run.report_path().display().to_string(),
        "leaderboard": board,
        "multiboard": multiboard,
        "ranked": ranked,
        "state": {
            "leaderboard_fingerprint": board_fingerprint,
            "multiboard_fingerprint": multiboard_fingerprint,
        },
        "acceptance": {
            "happy_ok": happy_ok,
            "edge_a_empty": empty_ok,
            "edge_b_width_rejected": width_rejected,
            "edge_c_oob_rejected": oob_rejected,
        }
    });

    let readback = run.write_report(&report)?;
    let persisted_board: Leaderboard =
        serde_json::from_value(readback.json["leaderboard"].clone())?;
    let persisted_mb: Multiboard = serde_json::from_value(readback.json["multiboard"].clone())?;
    ensure(
        persisted_board.state_fingerprint()? == board_fingerprint,
        "disk-readback leaderboard fingerprint matches in-memory",
    )?;
    ensure(
        persisted_mb.state_fingerprint()? == multiboard_fingerprint,
        "disk-readback multiboard fingerprint matches in-memory",
    )?;

    println!(
        "ISSUE840_WC3_LEADERBOARDS_FSV report={} sha256={} run_id={} top={} multiboard_gold={:?} lb_fp={} mb_fp={}",
        readback.path.display(),
        readback.sha256,
        run.run_id(),
        ranked[0].label,
        multiboard.get(1, 1).unwrap().value,
        board_fingerprint,
        multiboard_fingerprint
    );
    Ok(())
}
