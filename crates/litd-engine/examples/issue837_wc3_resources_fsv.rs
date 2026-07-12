//! Full-State-Verification harness for WC3-parity resources + upkeep (#837).
//!
//! Source of truth: the persisted `manual-fsv-report.json` on disk, reparsed by
//! `fsv_artifacts` independently of the in-memory build. The harness drives a real
//! resource economy (credit/spend, custom resources, upkeep-taxed income), then
//! reads the ledger back FROM DISK, re-deserializes it, recomputes its content
//! fingerprint, and asserts it equals the pre-persist fingerprint. Every acceptance
//! boolean gates the process exit (a failed verdict is a non-zero exit, #800 sec 2).
//!
//! Minimal-sufficient dataset (#800 sec 1): two players, the three canonical WC3
//! upkeep brackets (No/Low/High = 100/70/40%), one custom resource, plus three edge
//! cases (empty schedule, cap saturation, over-spend). This covers every branch of
//! the economy: tier selection, integer taxation, saturation, and loud rejection.

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    wc3_resources::{GOLD, LUMBER, MAX_RESOURCE_BALANCE, ResourceLedger, UpkeepTier},
};
use serde_json::json;

fn ensure(condition: bool, message: &str) -> Result<(), Box<dyn std::error::Error>> {
    if condition {
        Ok(())
    } else {
        Err(format!("ISSUE837 acceptance failed: {message}").into())
    }
}

fn wc3_upkeep_schedule() -> Vec<UpkeepTier> {
    vec![
        UpkeepTier {
            id: "no_upkeep".to_string(),
            food_floor: 0,
            income_numerator: 100,
            income_denominator: 100,
        },
        UpkeepTier {
            id: "low_upkeep".to_string(),
            food_floor: 51,
            income_numerator: 70,
            income_denominator: 100,
        },
        UpkeepTier {
            id: "high_upkeep".to_string(),
            food_floor: 81,
            income_numerator: 40,
            income_denominator: 100,
        },
    ]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue837_wc3_resources")?;

    // Happy path: drive a real economy through credit/spend/custom/income+upkeep.
    let mut ledger = ResourceLedger::new(wc3_upkeep_schedule())?;
    ledger.player(1).credit(GOLD, 500)?;
    ledger.player(1).credit(LUMBER, 200)?;
    ledger.player(1).try_spend(GOLD, 135)?; // buy a unit
    ledger.player(2).credit("favor", 7)?; // custom resource

    // No upkeep -> full income; then push player 1 into high upkeep and tax income.
    let no_upkeep_income = ledger.apply_income(1, GOLD, 100)?;
    ledger.player(1).food_used = 90; // above the 81 high-upkeep floor
    let high_upkeep_income = ledger.apply_income(1, GOLD, 100)?;

    let gold_p1 = ledger.get(1).unwrap().balance(GOLD);
    let lumber_p1 = ledger.get(1).unwrap().balance(LUMBER);
    let favor_p2 = ledger.get(2).unwrap().balance("favor");
    let expected_fingerprint = ledger.state_fingerprint()?;

    // Edge case A (empty schedule): a ledger with no upkeep tiers must be rejected.
    let empty_rejected = ResourceLedger::new(vec![]).is_err();

    // Edge case B (cap/limit): crediting past MAX saturates and credits 0 more.
    let mut cap_ledger = ResourceLedger::new(wc3_upkeep_schedule())?;
    let first = cap_ledger.player(1).credit(GOLD, MAX_RESOURCE_BALANCE)?;
    let overflow_credited = cap_ledger.player(1).credit(GOLD, 1_000_000)?;
    let cap_balance = cap_ledger.get(1).unwrap().balance(GOLD);

    // Edge case C (invalid/over-spend): spending more than the balance errors and
    // leaves the wallet untouched.
    let mut spend_ledger = ResourceLedger::new(wc3_upkeep_schedule())?;
    spend_ledger.player(1).credit(GOLD, 100)?;
    let overspend_rejected = spend_ledger.player(1).try_spend(GOLD, 101).is_err();
    let balance_after_rejected = spend_ledger.get(1).unwrap().balance(GOLD);

    let happy_ok = gold_p1 == 500 - 135 + no_upkeep_income + high_upkeep_income
        && no_upkeep_income == 100
        && high_upkeep_income == 40
        && lumber_p1 == 200
        && favor_p2 == 7;
    let edge_a_ok = empty_rejected;
    let edge_b_ok = first == MAX_RESOURCE_BALANCE
        && overflow_credited == 0
        && cap_balance == MAX_RESOURCE_BALANCE;
    let edge_c_ok = overspend_rejected && balance_after_rejected == 100;

    ensure(
        happy_ok,
        "happy-path economy (credit/spend/custom/upkeep income)",
    )?;
    ensure(edge_a_ok, "empty upkeep schedule rejected")?;
    ensure(edge_b_ok, "resource cap saturation")?;
    ensure(edge_c_ok, "over-spend rejected without mutating balance")?;

    let report = json!({
        "schema": "litd.engine.issue837.wc3_resources_fsv.v1",
        "issue": 837,
        "source_of_truth": run.report_path().display().to_string(),
        "ledger": ledger,
        "state": {
            "fingerprint": expected_fingerprint,
            "gold_p1": gold_p1,
            "lumber_p1": lumber_p1,
            "favor_p2": favor_p2,
            "no_upkeep_income": no_upkeep_income,
            "high_upkeep_income": high_upkeep_income,
        },
        "acceptance": {
            "happy_ok": happy_ok,
            "edge_a_empty_schedule_rejected": edge_a_ok,
            "edge_b_cap_saturation": edge_b_ok,
            "edge_c_overspend_rejected": edge_c_ok,
        }
    });

    let readback = run.write_report(&report)?;

    // Independent readback: reparse the ledger FROM DISK and prove the persisted
    // state fingerprints identically to the in-memory ledger.
    let persisted_ledger: ResourceLedger = serde_json::from_value(readback.json["ledger"].clone())?;
    let persisted_fingerprint = persisted_ledger.state_fingerprint()?;
    let persisted_state_fp = readback.json["state"]["fingerprint"]
        .as_str()
        .unwrap_or_default()
        .to_string();

    ensure(
        persisted_fingerprint == expected_fingerprint,
        "disk-readback ledger fingerprint matches in-memory",
    )?;
    ensure(
        persisted_state_fp == expected_fingerprint,
        "persisted report fingerprint matches expected",
    )?;

    println!(
        "ISSUE837_WC3_RESOURCES_FSV report={} sha256={} run_id={} gold_p1={} favor_p2={} fingerprint={} disk_fingerprint={}",
        readback.path.display(),
        readback.sha256,
        run.run_id(),
        gold_p1,
        favor_p2,
        expected_fingerprint,
        persisted_fingerprint
    );
    Ok(())
}
