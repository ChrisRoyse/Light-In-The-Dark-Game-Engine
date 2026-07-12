use super::*;

#[test]
fn leaderboard_ranks_descending_with_label_tiebreak() {
    let mut board = Leaderboard::new("Kills");
    board.set_value("Bob", 5).unwrap();
    board.set_value("Ann", 10).unwrap();
    board.set_value("Cid", 10).unwrap();
    let ranked = board.ranked();
    assert_eq!(ranked[0].label, "Ann"); // value 10, tie broken by label
    assert_eq!(ranked[0].rank, 1);
    assert_eq!(ranked[1].label, "Cid");
    assert_eq!(ranked[1].rank, 2);
    assert_eq!(ranked[2].label, "Bob");
    assert_eq!(ranked[2].rank, 3);
}

#[test]
fn set_value_updates_existing_row() {
    let mut board = Leaderboard::new("Score");
    board.set_value("Ann", 1).unwrap();
    board.set_value("Ann", 42).unwrap();
    assert_eq!(board.rows.len(), 1);
    assert_eq!(board.ranked()[0].value, 42);
}

#[test]
fn empty_leaderboard_ranks_empty() {
    let board = Leaderboard::new("Empty");
    assert!(board.ranked().is_empty());
}

#[test]
fn empty_label_rejected() {
    let mut board = Leaderboard::new("x");
    assert!(board.set_value("", 1).is_err());
}

#[test]
fn multiboard_enforces_column_width() {
    let mut board = Multiboard::new("Players", 3).unwrap();
    board
        .push_row(vec![
            MultiboardCell::text("Name"),
            MultiboardCell::text("Gold"),
            MultiboardCell::text("Kills"),
        ])
        .unwrap();
    // Wrong width is rejected.
    assert!(
        board
            .push_row(vec![MultiboardCell::text("only one")])
            .is_err()
    );
    assert_eq!(board.rows.len(), 1);
}

#[test]
fn multiboard_set_cell_bounds_checked() {
    let mut board = Multiboard::new("Players", 2).unwrap();
    board
        .push_row(vec![
            MultiboardCell::text("a"),
            MultiboardCell::stat("b", 0),
        ])
        .unwrap();
    board
        .set_cell(0, 1, MultiboardCell::stat("gold", 500))
        .unwrap();
    assert_eq!(board.get(0, 1).unwrap().value, Some(500));
    assert!(board.set_cell(0, 5, MultiboardCell::text("x")).is_err());
    assert!(board.set_cell(9, 0, MultiboardCell::text("x")).is_err());
}

#[test]
fn multiboard_zero_columns_rejected() {
    assert!(Multiboard::new("x", 0).is_err());
}

#[test]
fn leaderboard_fingerprint_is_deterministic_and_sensitive() {
    let mut a = Leaderboard::new("K");
    let mut b = Leaderboard::new("K");
    a.set_value("Ann", 3).unwrap();
    b.set_value("Ann", 3).unwrap();
    assert_eq!(
        a.state_fingerprint().unwrap(),
        b.state_fingerprint().unwrap()
    );
    b.set_value("Ann", 4).unwrap();
    assert_ne!(
        a.state_fingerprint().unwrap(),
        b.state_fingerprint().unwrap()
    );
}

#[test]
fn multiboard_fingerprint_is_deterministic() {
    let mut a = Multiboard::new("P", 1).unwrap();
    let mut b = Multiboard::new("P", 1).unwrap();
    a.push_row(vec![MultiboardCell::stat("x", 1)]).unwrap();
    b.push_row(vec![MultiboardCell::stat("x", 1)]).unwrap();
    assert_eq!(
        a.state_fingerprint().unwrap(),
        b.state_fingerprint().unwrap()
    );
}
