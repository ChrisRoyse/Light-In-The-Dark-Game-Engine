use super::*;
use crate::match_players::{ForceId, PlayerController};

fn two_v_two() -> MatchPlayers {
    // Force 0 = {0,1}, Force 1 = {2,3}, teams allied within force.
    let mut m = MatchPlayers::new();
    for (id, force) in [(0, 0), (1, 0), (2, 1), (3, 1)] {
        m.add_player(PlayerId(id), ForceId(force), PlayerController::Human)
            .unwrap();
    }
    m.apply_force_defaults();
    m
}

fn presence(pairs: &[(u32, u32)]) -> Vec<PlayerPresence> {
    pairs
        .iter()
        .map(|(p, u)| PlayerPresence {
            player: PlayerId(*p),
            remaining_units: *u,
        })
        .collect()
}

#[test]
fn all_forces_alive_is_ongoing() {
    let m = two_v_two();
    let eval = evaluate(
        &m,
        &presence(&[(0, 5), (1, 5), (2, 5), (3, 5)]),
        VictoryRules::default(),
    )
    .unwrap();
    assert_eq!(eval.outcome, GameOutcome::Ongoing);
    assert!(eval.newly_defeated.is_empty());
}

#[test]
fn one_team_wiped_gives_victory_to_other_team() {
    let m = two_v_two();
    let eval = evaluate(
        &m,
        &presence(&[(0, 3), (1, 4), (2, 0), (3, 0)]),
        VictoryRules::default(),
    )
    .unwrap();
    assert_eq!(
        eval.outcome,
        GameOutcome::Victory {
            winners: vec![PlayerId(0), PlayerId(1)]
        }
    );
    assert_eq!(eval.newly_defeated, vec![PlayerId(2), PlayerId(3)]);
}

#[test]
fn mutual_elimination_is_draw() {
    let m = two_v_two();
    let eval = evaluate(
        &m,
        &presence(&[(0, 0), (1, 0), (2, 0), (3, 0)]),
        VictoryRules::default(),
    )
    .unwrap();
    assert_eq!(eval.outcome, GameOutcome::Draw);
    assert_eq!(eval.newly_defeated.len(), 4);
}

#[test]
fn ffa_last_player_standing_wins() {
    let mut m = MatchPlayers::new();
    for id in 0..3 {
        m.add_player(PlayerId(id), ForceId(id), PlayerController::Human)
            .unwrap();
    }
    // No alliances -> every survivor is its own component.
    let eval = evaluate(
        &m,
        &presence(&[(0, 0), (1, 7), (2, 0)]),
        VictoryRules::default(),
    )
    .unwrap();
    assert_eq!(
        eval.outcome,
        GameOutcome::Victory {
            winners: vec![PlayerId(1)]
        }
    );
}

#[test]
fn missing_presence_for_active_player_errors() {
    let m = two_v_two();
    let err = evaluate(
        &m,
        &presence(&[(0, 1), (1, 1), (2, 1)]),
        VictoryRules::default(),
    )
    .unwrap_err();
    assert!(matches!(err, EngineError::MatchInvalid { .. }));
}

#[test]
fn unknown_and_duplicate_presence_error() {
    let m = two_v_two();
    assert!(
        evaluate(
            &m,
            &presence(&[(0, 1), (1, 1), (2, 1), (3, 1), (9, 1)]),
            VictoryRules::default()
        )
        .is_err()
    );
    assert!(
        evaluate(
            &m,
            &presence(&[(0, 1), (0, 1), (1, 1), (2, 1), (3, 1)]),
            VictoryRules::default()
        )
        .is_err()
    );
}

#[test]
fn apply_commits_defeat_and_screen_reflects_it() {
    let mut m = two_v_two();
    let eval = evaluate(
        &m,
        &presence(&[(0, 2), (1, 2), (2, 0), (3, 0)]),
        VictoryRules::default(),
    )
    .unwrap();
    eval.apply(&mut m).unwrap();
    assert_eq!(
        m.player(PlayerId(2)).unwrap().status,
        PlayerStatus::Defeated
    );
    assert_eq!(m.player(PlayerId(0)).unwrap().status, PlayerStatus::Active);

    let screen = eval.game_over_screen();
    assert_eq!(screen.result_for(PlayerId(0)), MatchResult::Victory);
    assert_eq!(screen.result_for(PlayerId(2)), MatchResult::Defeat);
    assert_eq!(MatchResult::Victory.banner(), "VICTORY!");
}

#[test]
fn neutral_players_never_affect_outcome() {
    let mut m = MatchPlayers::new();
    m.add_player(PlayerId(0), ForceId(0), PlayerController::Human)
        .unwrap();
    m.add_player(PlayerId(1), ForceId(1), PlayerController::Human)
        .unwrap();
    m.add_player(PlayerId(9), ForceId(9), PlayerController::Neutral)
        .unwrap();
    // Neutral needs no presence; one competitor left -> victory.
    let eval = evaluate(&m, &presence(&[(0, 5), (1, 0)]), VictoryRules::default()).unwrap();
    assert_eq!(
        eval.outcome,
        GameOutcome::Victory {
            winners: vec![PlayerId(0)]
        }
    );
}
