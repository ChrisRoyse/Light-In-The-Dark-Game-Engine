use super::*;

fn quit_dialog() -> Dialog {
    let mut dialog = Dialog::new("quit", "Leave?", "Are you sure?").unwrap();
    dialog.add_button("yes", "Yes", Some('y')).unwrap();
    dialog.add_button("no", "No", Some('n')).unwrap();
    dialog
}

#[test]
fn click_resolves_to_button_event() {
    let dialog = quit_dialog();
    let click = dialog.click("no").unwrap();
    assert_eq!(click.dialog_id, "quit");
    assert_eq!(click.button_id, "no");
    assert_eq!(click.button_index, 1);
}

#[test]
fn click_unknown_button_errors() {
    let dialog = quit_dialog();
    assert!(dialog.click("maybe").is_err());
}

#[test]
fn empty_dialog_click_always_errors() {
    let dialog = Dialog::new("d", "t", "m").unwrap();
    assert!(dialog.click("anything").is_err());
}

#[test]
fn duplicate_button_id_rejected() {
    let mut dialog = quit_dialog();
    assert!(dialog.add_button("yes", "Yep", None).is_err());
}

#[test]
fn empty_ids_rejected() {
    assert!(Dialog::new("", "t", "m").is_err());
    let mut dialog = Dialog::new("d", "t", "m").unwrap();
    assert!(dialog.add_button("", "x", None).is_err());
}

#[test]
fn hotkey_is_uppercased() {
    let dialog = quit_dialog();
    assert_eq!(dialog.buttons[0].hotkey, Some('Y'));
}

fn hud() -> UiFrame {
    UiFrame::new("hud", FrameKind::Container)
        .with_child(UiFrame::new("banner", FrameKind::Text).with_text("Victory"))
        .with_child(
            UiFrame::new("panel", FrameKind::Container)
                .with_child(UiFrame::new("score", FrameKind::Text).with_text("Score: 10")),
        )
}

#[test]
fn ui_frame_find_is_recursive() {
    let root = hud();
    assert!(root.find("score").is_some());
    assert!(root.find("missing").is_none());
}

#[test]
fn ui_frame_set_visible_and_projection() {
    let mut root = hud();
    assert_eq!(
        root.visible_text(),
        vec!["Victory".to_string(), "Score: 10".to_string()]
    );
    // Hiding the panel hides its descendant text too.
    root.set_visible("panel", false).unwrap();
    assert_eq!(root.visible_text(), vec!["Victory".to_string()]);
}

#[test]
fn ui_frame_set_visible_unknown_errors() {
    let mut root = hud();
    assert!(root.set_visible("nope", false).is_err());
}

#[test]
fn dialog_fingerprint_is_deterministic_and_sensitive() {
    let a = quit_dialog();
    let b = quit_dialog();
    assert_eq!(
        a.state_fingerprint().unwrap(),
        b.state_fingerprint().unwrap()
    );
    let mut c = quit_dialog();
    c.add_button("cancel", "Cancel", None).unwrap();
    assert_ne!(
        a.state_fingerprint().unwrap(),
        c.state_fingerprint().unwrap()
    );
}
