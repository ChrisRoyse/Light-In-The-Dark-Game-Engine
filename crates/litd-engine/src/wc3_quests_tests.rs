use super::*;

fn item(text: &str) -> QuestItem {
    QuestItem {
        text: text.to_string(),
        completed: false,
    }
}

fn seeded() -> QuestJournal {
    let mut journal = QuestJournal::new();
    journal
        .create(
            "main_rescue",
            "Rescue the Prince",
            "Free the prince from the keep.",
            true,
            vec![item("Reach the keep"), item("Free the prince")],
        )
        .unwrap();
    journal
        .create("side_gold", "Gather Gold", "Optional.", false, vec![])
        .unwrap();
    journal
}

#[test]
fn create_discover_complete_flow() {
    let mut journal = seeded();
    assert_eq!(
        journal.get("main_rescue").unwrap().state,
        QuestState::Undiscovered
    );
    journal.discover("main_rescue").unwrap();
    journal.complete_item("main_rescue", 0).unwrap();
    journal.complete_item("main_rescue", 1).unwrap();
    journal.complete("main_rescue").unwrap();
    assert_eq!(
        journal.get("main_rescue").unwrap().state,
        QuestState::Completed
    );
    assert!(
        journal
            .get("main_rescue")
            .unwrap()
            .items
            .iter()
            .all(|i| i.completed)
    );
}

#[test]
fn terminal_quest_is_frozen() {
    let mut journal = seeded();
    journal.discover("main_rescue").unwrap();
    journal.complete("main_rescue").unwrap();
    // Cannot re-complete, re-fail, or edit items on a terminal quest.
    assert!(journal.complete("main_rescue").is_err());
    assert!(journal.fail("main_rescue").is_err());
    assert!(journal.complete_item("main_rescue", 0).is_err());
}

#[test]
fn discover_twice_errors() {
    let mut journal = seeded();
    journal.discover("main_rescue").unwrap();
    assert!(journal.discover("main_rescue").is_err());
}

#[test]
fn unknown_quest_errors() {
    let mut journal = seeded();
    assert!(journal.discover("nope").is_err());
    assert!(journal.complete("nope").is_err());
    assert!(journal.complete_item("nope", 0).is_err());
}

#[test]
fn bad_item_index_errors() {
    let mut journal = seeded();
    journal.discover("main_rescue").unwrap();
    assert!(journal.complete_item("main_rescue", 99).is_err());
}

#[test]
fn duplicate_and_empty_id_rejected() {
    let mut journal = seeded();
    assert!(
        journal
            .create("main_rescue", "x", "y", true, vec![])
            .is_err()
    );
    assert!(journal.create("", "x", "y", true, vec![]).is_err());
}

#[test]
fn all_required_completed_gates_on_required_only() {
    let mut journal = seeded();
    journal.discover("main_rescue").unwrap();
    journal.discover("side_gold").unwrap();
    assert!(!journal.all_required_completed());
    journal.complete("main_rescue").unwrap();
    // Optional quest still open, but victory only needs required quests.
    assert!(journal.all_required_completed());
}

#[test]
fn empty_journal_has_no_required_completion() {
    let journal = QuestJournal::new();
    assert!(!journal.all_required_completed());
    assert!(journal.log_view().entries.is_empty());
}

#[test]
fn log_view_orders_required_first_and_hides_undiscovered() {
    let mut journal = seeded();
    journal.discover("side_gold").unwrap();
    // main_rescue still undiscovered -> hidden.
    let view = journal.log_view();
    assert_eq!(view.entries.len(), 1);
    assert_eq!(view.entries[0].id, "side_gold");
    journal.discover("main_rescue").unwrap();
    let view = journal.log_view();
    assert_eq!(view.entries.len(), 2);
    // required (main_rescue) sorts before optional (side_gold).
    assert_eq!(view.entries[0].id, "main_rescue");
    assert!(view.entries[0].required);
}

#[test]
fn state_fingerprint_is_deterministic() {
    let a = seeded();
    let b = seeded();
    assert_eq!(
        a.state_fingerprint().unwrap(),
        b.state_fingerprint().unwrap()
    );
    let mut c = seeded();
    c.discover("main_rescue").unwrap();
    assert_ne!(
        a.state_fingerprint().unwrap(),
        c.state_fingerprint().unwrap()
    );
}
