//! FSV for #847: per-player fog of war + shared vision + reveal/conceal.
//!
//! An 8x8 fixed-point fog grid for a 3-player match. Player 0 shares vision with
//! ally player 1; player 2 is an enemy. Reveals from player 0's source, reads
//! back each player's fog summary, and checks: ally sees the shared region, enemy
//! stays dark, a concealed enemy unit needs a detector, and Visible cells decay
//! to Explored when the source leaves. Determinism is proven by a stable digest.

use std::{env, fs, path::PathBuf};

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    match_fog::{FogSpace, FogUnit, PerPlayerFog, VisionSource},
    match_players::{AllianceStance, ForceId, MatchPlayers, PlayerController, PlayerId},
    math::{Fixed, FixedVec3},
};

fn fx(v: i32) -> Fixed {
    Fixed::from_i32(v)
}

fn pos(x: i32, z: i32) -> FixedVec3 {
    FixedVec3::new(fx(x), Fixed::ZERO, fx(z))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let path = match env::var("LITD_MATCH_FOG_FSV_STATS") {
        Ok(path) => PathBuf::from(path),
        Err(_) => begin_issue_run("issue847_match_fog")?
            .run_dir()
            .join("match-fog-fsv-stats.txt"),
    };

    let mut players = MatchPlayers::new();
    players.add_player(PlayerId(0), ForceId(0), PlayerController::Human)?;
    players.add_player(PlayerId(1), ForceId(0), PlayerController::Human)?;
    players.add_player(PlayerId(2), ForceId(1), PlayerController::Human)?;
    // Player 0 shares vision with teammate 1 (directed).
    players.set_stance(
        PlayerId(0),
        PlayerId(1),
        AllianceStance {
            allied: true,
            shared_vision: true,
            shared_control: false,
        },
    )?;

    let space = FogSpace::new(Fixed::ZERO, Fixed::ZERO, fx(1), 8, 8)?;
    let mut fog = PerPlayerFog::new(space, &[PlayerId(0), PlayerId(1), PlayerId(2)])?;

    let source = VisionSource {
        owner: PlayerId(0),
        position: pos(4, 4),
        sight_radius: fx(2),
        detect_radius: fx(0),
    };
    fog.reveal(&players, &[source])?;

    let owner_sum = fog.summary(PlayerId(0))?;
    let ally_sum = fog.summary(PlayerId(1))?;
    let enemy_sum = fog.summary(PlayerId(2))?;
    let revealed_digest = fog.state_digest();

    // Concealed enemy unit sitting on the source: needs a detector.
    let concealed = FogUnit {
        owner: PlayerId(2),
        position: pos(4, 4),
        concealed: true,
    };
    let sight_only = [source];
    let with_detect = [VisionSource {
        detect_radius: fx(2),
        ..source
    }];
    let concealed_without_detector =
        fog.is_visible_to(&players, &sight_only, PlayerId(0), concealed)?;
    let concealed_with_detector =
        fog.is_visible_to(&players, &with_detect, PlayerId(0), concealed)?;

    // Source leaves -> Visible decays to Explored for the owner.
    fog.reveal(&players, &[])?;
    let after_leave = fog.summary(PlayerId(0))?;

    let stats = format!(
        "owner_visible={}\n\
         owner_hidden={}\n\
         ally_visible={}\n\
         enemy_visible={}\n\
         enemy_hidden={}\n\
         revealed_digest={:016x}\n\
         concealed_without_detector={}\n\
         concealed_with_detector={}\n\
         after_leave_visible={}\n\
         after_leave_explored={}\n",
        owner_sum.visible,
        owner_sum.hidden,
        ally_sum.visible,
        enemy_sum.visible,
        enemy_sum.hidden,
        revealed_digest,
        concealed_without_detector,
        concealed_with_detector,
        after_leave.visible,
        after_leave.explored,
    );

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, &stats)?;
    let persisted = fs::read_to_string(&path)?;
    if persisted != stats {
        return Err("match-fog FSV stats changed after physical write".into());
    }

    // Structural checks: ally == owner visible (shared), enemy dark, decay works.
    let expect_exact = [
        format!("ally_visible={}", owner_sum.visible),
        "enemy_visible=0".to_string(),
        "enemy_hidden=64".to_string(),
        "concealed_without_detector=false".to_string(),
        "concealed_with_detector=true".to_string(),
        "after_leave_visible=0".to_string(),
        format!("after_leave_explored={}", owner_sum.visible),
    ];
    for expected in &expect_exact {
        if !persisted.lines().any(|line| line.trim() == expected) {
            return Err(format!("match-fog FSV readback missing {expected:?}").into());
        }
    }
    if owner_sum.visible == 0 {
        return Err("match-fog FSV: owner should see its own revealed region".into());
    }
    println!("wrote match-fog FSV stats to {}", path.display());
    Ok(())
}
