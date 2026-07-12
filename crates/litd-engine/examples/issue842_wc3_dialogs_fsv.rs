//! Full-State-Verification harness for WC3-parity dialogs + buttons + UI frames (#842).
//!
//! Drives a real dialog (click -> deterministic button event) and a custom UI frame tree
//! (recursive visibility + visible-text projection), reads the dialog back FROM DISK, and
//! proves its persisted fingerprint matches. Every acceptance boolean gates the exit.
//!
//! Minimal-sufficient dataset (#800 sec 1): a two-button quit dialog plus a three-node
//! HUD frame tree -- enough to prove click resolution, hotkey normalization, recursive
//! find/visibility, and text projection; three edge cases cover the unknown-button click,
//! the empty-dialog click, and an unknown frame visibility toggle.

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    wc3_dialogs::{Dialog, FrameKind, UiFrame},
};
use serde_json::json;

fn ensure(condition: bool, message: &str) -> Result<(), Box<dyn std::error::Error>> {
    if condition {
        Ok(())
    } else {
        Err(format!("ISSUE842 acceptance failed: {message}").into())
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue842_wc3_dialogs")?;

    let mut dialog = Dialog::new("quit", "Leave?", "Are you sure?")?;
    dialog.add_button("yes", "Yes", Some('y'))?;
    dialog.add_button("no", "No", Some('n'))?;
    let click = dialog.click("no")?;
    let dialog_fingerprint = dialog.state_fingerprint()?;

    let mut hud = UiFrame::new("hud", FrameKind::Container)
        .with_child(UiFrame::new("banner", FrameKind::Text).with_text("Victory"))
        .with_child(
            UiFrame::new("panel", FrameKind::Container)
                .with_child(UiFrame::new("score", FrameKind::Text).with_text("Score: 10")),
        );
    let all_text = hud.visible_text();
    hud.set_visible("panel", false)?;
    let after_hide = hud.visible_text();

    // Edge A: clicking an unknown button errors.
    let unknown_click = dialog.click("maybe").is_err();

    // Edge B: an empty dialog cannot be answered.
    let empty_dialog = Dialog::new("d", "t", "m")?;
    let empty_click = empty_dialog.click("anything").is_err();

    // Edge C: toggling an unknown frame errors.
    let unknown_frame = hud.set_visible("ghost", true).is_err();

    let happy_ok = click.button_id == "no"
        && click.button_index == 1
        && dialog.buttons[0].hotkey == Some('Y')
        && all_text == vec!["Victory".to_string(), "Score: 10".to_string()]
        && after_hide == vec!["Victory".to_string()];

    ensure(
        happy_ok,
        "dialog click + hotkey + frame visibility projection",
    )?;
    ensure(unknown_click, "unknown button click rejected")?;
    ensure(empty_click, "empty dialog click rejected")?;
    ensure(unknown_frame, "unknown frame visibility toggle rejected")?;

    let report = json!({
        "schema": "litd.engine.issue842.wc3_dialogs_fsv.v1",
        "issue": 842,
        "source_of_truth": run.report_path().display().to_string(),
        "dialog": dialog,
        "click": click,
        "hud": hud,
        "state": { "dialog_fingerprint": dialog_fingerprint },
        "acceptance": {
            "happy_ok": happy_ok,
            "edge_a_unknown_click": unknown_click,
            "edge_b_empty_click": empty_click,
            "edge_c_unknown_frame": unknown_frame,
        }
    });

    let readback = run.write_report(&report)?;
    let persisted: Dialog = serde_json::from_value(readback.json["dialog"].clone())?;
    ensure(
        persisted.state_fingerprint()? == dialog_fingerprint,
        "disk-readback dialog fingerprint matches in-memory",
    )?;

    println!(
        "ISSUE842_WC3_DIALOGS_FSV report={} sha256={} run_id={} clicked={} dialog_fp={}",
        readback.path.display(),
        readback.sha256,
        run.run_id(),
        click.button_id,
        dialog_fingerprint
    );
    Ok(())
}
