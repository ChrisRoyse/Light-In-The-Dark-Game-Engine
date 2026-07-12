//! FSV for #836: players/forces/teams + alliances + shared vision/control.
//!
//! Builds a 2v2 match (forces 0 and 1), applies team defaults, then adds a
//! one-directional cross-team vision grant. Reads back the roster, directed
//! stances, vision-donor sets, and the deterministic digest, and exercises three
//! edge cases (duplicate id, self-stance, unknown-player stance). Source of truth
//! is the in-memory `MatchPlayers`; every claim is re-read after the fact.

use std::{env, fs, path::PathBuf};

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    match_players::{AllianceStance, ForceId, MatchPlayers, PlayerController, PlayerId},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let path = match env::var("LITD_MATCH_PLAYERS_FSV_STATS") {
        Ok(path) => PathBuf::from(path),
        Err(_) => begin_issue_run("issue836_match_players")?
            .run_dir()
            .join("match-players-fsv-stats.txt"),
    };

    let mut players = MatchPlayers::new();
    for (id, force) in [(0, 0), (1, 0), (2, 1), (3, 1)] {
        players.add_player(PlayerId(id), ForceId(force), PlayerController::Human)?;
    }
    players.apply_force_defaults();
    // Cross-team: player 2 grants vision to player 0 only (one-directional).
    players.set_stance(
        PlayerId(2),
        PlayerId(0),
        AllianceStance {
            allied: false,
            shared_vision: true,
            shared_control: false,
        },
    )?;
    let digest = players.state_digest();

    // Edge cases must all fail loudly.
    let dup_err = players
        .add_player(PlayerId(1), ForceId(0), PlayerController::Human)
        .is_err();
    let self_err = players
        .set_stance(PlayerId(0), PlayerId(0), AllianceStance::TEAM)
        .is_err();
    let unknown_err = players
        .set_stance(PlayerId(0), PlayerId(9), AllianceStance::TEAM)
        .is_err();

    let team0 = players.force_members(ForceId(0));
    let donors0 = players.vision_donors(PlayerId(0));
    let donors2 = players.vision_donors(PlayerId(2));

    let stats = format!(
        "player_count={}\n\
         forces={:?}\n\
         force0_members={:?}\n\
         team_ally_0_1={}\n\
         team_ally_0_2={}\n\
         shared_vision_2_to_0={}\n\
         shared_vision_0_to_2={}\n\
         vision_donors_0={:?}\n\
         vision_donors_2={:?}\n\
         shared_control_0_1={}\n\
         digest={:016x}\n\
         edge_duplicate_id_rejected={}\n\
         edge_self_stance_rejected={}\n\
         edge_unknown_player_rejected={}\n",
        players.player_count(),
        players.forces().iter().map(|f| f.0).collect::<Vec<_>>(),
        team0.iter().map(|p| p.0).collect::<Vec<_>>(),
        players.are_mutually_allied(PlayerId(0), PlayerId(1)),
        players.are_mutually_allied(PlayerId(0), PlayerId(2)),
        players.shares_vision(PlayerId(2), PlayerId(0)),
        players.shares_vision(PlayerId(0), PlayerId(2)),
        donors0.iter().map(|p| p.0).collect::<Vec<_>>(),
        donors2.iter().map(|p| p.0).collect::<Vec<_>>(),
        players.shares_control(PlayerId(0), PlayerId(1)),
        digest,
        dup_err,
        self_err,
        unknown_err,
    );

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, &stats)?;
    let persisted = fs::read_to_string(&path)?;
    if persisted != stats {
        return Err("match-players FSV stats changed after physical write".into());
    }
    for expected in [
        "player_count=4",
        "forces=[0, 1]",
        "force0_members=[0, 1]",
        "team_ally_0_1=true",
        "team_ally_0_2=false",
        "shared_vision_2_to_0=true",
        "shared_vision_0_to_2=false",
        "vision_donors_0=[0, 1, 2]",
        "vision_donors_2=[2, 3]",
        "shared_control_0_1=false",
        "edge_duplicate_id_rejected=true",
        "edge_self_stance_rejected=true",
        "edge_unknown_player_rejected=true",
    ] {
        if !persisted.lines().any(|line| line.trim() == expected) {
            return Err(format!("match-players FSV readback missing {expected:?}").into());
        }
    }
    println!("wrote match-players FSV stats to {}", path.display());
    Ok(())
}
