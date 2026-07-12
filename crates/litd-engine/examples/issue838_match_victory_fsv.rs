//! FSV for #838: victory/defeat conditions + game-over flow.
//!
//! A 2v2 match where force 1 is wiped out. Evaluates the outcome, commits the
//! game-over statuses onto the roster, and builds the per-player game-over
//! screen. Edge cases: mutual elimination -> Draw, all-alive -> Ongoing, and a
//! missing presence for an active player -> loud error. Source of truth is the
//! `MatchPlayers` roster; statuses are re-read after `apply`.

use std::{env, fs, path::PathBuf};

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    match_players::{ForceId, MatchPlayers, PlayerController, PlayerId},
    match_victory::{GameOutcome, MatchResult, PlayerPresence, VictoryRules, evaluate},
};

fn roster() -> Result<MatchPlayers, Box<dyn std::error::Error>> {
    let mut m = MatchPlayers::new();
    for (id, force) in [(0, 0), (1, 0), (2, 1), (3, 1)] {
        m.add_player(PlayerId(id), ForceId(force), PlayerController::Human)?;
    }
    m.apply_force_defaults();
    Ok(m)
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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let path = match env::var("LITD_MATCH_VICTORY_FSV_STATS") {
        Ok(path) => PathBuf::from(path),
        Err(_) => begin_issue_run("issue838_match_victory")?
            .run_dir()
            .join("match-victory-fsv-stats.txt"),
    };

    // Happy path: force 1 wiped, force 0 wins.
    let mut players = roster()?;
    let eval = evaluate(
        &players,
        &presence(&[(0, 3), (1, 4), (2, 0), (3, 0)]),
        VictoryRules::default(),
    )?;
    let win_desc = match &eval.outcome {
        GameOutcome::Victory { winners } => {
            format!(
                "Victory{:?}",
                winners.iter().map(|p| p.0).collect::<Vec<_>>()
            )
        }
        other => format!("{other:?}"),
    };
    eval.apply(&mut players)?;
    let screen = eval.game_over_screen();

    // Edge: mutual elimination -> Draw.
    let draw = evaluate(
        &roster()?,
        &presence(&[(0, 0), (1, 0), (2, 0), (3, 0)]),
        VictoryRules::default(),
    )?
    .outcome;
    // Edge: all alive -> Ongoing.
    let ongoing = evaluate(
        &roster()?,
        &presence(&[(0, 1), (1, 1), (2, 1), (3, 1)]),
        VictoryRules::default(),
    )?
    .outcome;
    // Edge: missing presence for active player -> error.
    let missing_err = evaluate(
        &roster()?,
        &presence(&[(0, 1), (1, 1), (2, 1)]),
        VictoryRules::default(),
    )
    .is_err();

    let stats = format!(
        "outcome={win_desc}\n\
         newly_defeated={:?}\n\
         player2_status_after_apply={:?}\n\
         player0_status_after_apply={:?}\n\
         screen_result_player0={:?}\n\
         screen_result_player2={:?}\n\
         victory_banner={}\n\
         edge_draw={:?}\n\
         edge_ongoing={:?}\n\
         edge_missing_presence_rejected={}\n",
        eval.newly_defeated.iter().map(|p| p.0).collect::<Vec<_>>(),
        players.player(PlayerId(2)).map(|s| s.status),
        players.player(PlayerId(0)).map(|s| s.status),
        screen.result_for(PlayerId(0)),
        screen.result_for(PlayerId(2)),
        MatchResult::Victory.banner(),
        draw,
        ongoing,
        missing_err,
    );

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, &stats)?;
    let persisted = fs::read_to_string(&path)?;
    if persisted != stats {
        return Err("match-victory FSV stats changed after physical write".into());
    }
    for expected in [
        "outcome=Victory[0, 1]",
        "newly_defeated=[2, 3]",
        "player2_status_after_apply=Some(Defeated)",
        "player0_status_after_apply=Some(Active)",
        "screen_result_player0=Victory",
        "screen_result_player2=Defeat",
        "victory_banner=VICTORY!",
        "edge_draw=Draw",
        "edge_ongoing=Ongoing",
        "edge_missing_presence_rejected=true",
    ] {
        if !persisted.lines().any(|line| line.trim() == expected) {
            return Err(format!("match-victory FSV readback missing {expected:?}").into());
        }
    }
    println!("wrote match-victory FSV stats to {}", path.display());
    Ok(())
}
