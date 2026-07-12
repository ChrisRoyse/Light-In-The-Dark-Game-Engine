//! Full-State-Verification harness for WC3-parity quests + quest log (#839).
//!
//! Drives a real quest journal through the create -> discover -> complete-items ->
//! complete flow, checks the victory gate, then reads the journal back FROM DISK and
//! proves the persisted fingerprint matches. Every acceptance boolean gates the exit.
//!
//! Minimal-sufficient dataset (#800 sec 1): one required quest with two checklist items
//! plus one optional quest -- enough to exercise the state machine, the required-only
//! victory gate, and the log projection; three edge cases cover terminal-freeze,
//! unknown-quest, and the empty journal.

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    wc3_quests::{QuestItem, QuestJournal, QuestState},
};
use serde_json::json;

fn ensure(condition: bool, message: &str) -> Result<(), Box<dyn std::error::Error>> {
    if condition {
        Ok(())
    } else {
        Err(format!("ISSUE839 acceptance failed: {message}").into())
    }
}

fn item(text: &str) -> QuestItem {
    QuestItem {
        text: text.to_string(),
        completed: false,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue839_wc3_quests")?;

    let mut journal = QuestJournal::new();
    journal.create(
        "main_rescue",
        "Rescue the Prince",
        "Free the prince from the keep.",
        true,
        vec![item("Reach the keep"), item("Free the prince")],
    )?;
    journal.create(
        "side_gold",
        "Gather Gold",
        "Optional bounty.",
        false,
        vec![],
    )?;

    journal.discover("main_rescue")?;
    journal.discover("side_gold")?;
    journal.complete_item("main_rescue", 0)?;
    let before_victory = journal.all_required_completed();
    journal.complete_item("main_rescue", 1)?;
    journal.complete("main_rescue")?;
    let after_victory = journal.all_required_completed();

    let log = journal.log_view();
    let expected_fingerprint = journal.state_fingerprint()?;

    // Edge A: a terminal quest is frozen.
    let terminal_frozen = journal.complete("main_rescue").is_err()
        && journal.fail("main_rescue").is_err()
        && journal.complete_item("main_rescue", 0).is_err();

    // Edge B: unknown quest references error.
    let unknown_errors = journal.discover("ghost").is_err() && journal.complete("ghost").is_err();

    // Edge C: empty journal has no victory and an empty log.
    let empty = QuestJournal::new();
    let empty_ok = !empty.all_required_completed() && empty.log_view().entries.is_empty();

    let happy_ok = !before_victory
        && after_victory
        && journal.get("main_rescue").unwrap().state == QuestState::Completed
        && log.entries.len() == 2
        && log.entries[0].id == "main_rescue"; // required sorts first

    ensure(
        happy_ok,
        "quest create/discover/complete flow + victory gate",
    )?;
    ensure(terminal_frozen, "terminal quest frozen")?;
    ensure(unknown_errors, "unknown quest references error")?;
    ensure(empty_ok, "empty journal has no victory and empty log")?;

    let report = json!({
        "schema": "litd.engine.issue839.wc3_quests_fsv.v1",
        "issue": 839,
        "source_of_truth": run.report_path().display().to_string(),
        "journal": journal,
        "log_view": log,
        "state": { "fingerprint": expected_fingerprint, "victory": after_victory },
        "acceptance": {
            "happy_ok": happy_ok,
            "edge_a_terminal_frozen": terminal_frozen,
            "edge_b_unknown_errors": unknown_errors,
            "edge_c_empty_journal": empty_ok,
        }
    });

    let readback = run.write_report(&report)?;
    let persisted: QuestJournal = serde_json::from_value(readback.json["journal"].clone())?;
    let persisted_fingerprint = persisted.state_fingerprint()?;
    ensure(
        persisted_fingerprint == expected_fingerprint,
        "disk-readback journal fingerprint matches in-memory",
    )?;

    println!(
        "ISSUE839_WC3_QUESTS_FSV report={} sha256={} run_id={} victory={} log_entries={} fingerprint={} disk_fingerprint={}",
        readback.path.display(),
        readback.sha256,
        run.run_id(),
        after_victory,
        log.entries.len(),
        expected_fingerprint,
        persisted_fingerprint
    );
    Ok(())
}
