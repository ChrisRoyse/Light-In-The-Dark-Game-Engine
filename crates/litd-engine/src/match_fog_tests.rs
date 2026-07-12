use super::*;
use crate::match_players::{AllianceStance, ForceId, PlayerController};

fn fx(v: i32) -> Fixed {
    Fixed::from_i32(v)
}

fn pos(x: i32, z: i32) -> FixedVec3 {
    FixedVec3::new(fx(x), Fixed::ZERO, fx(z))
}

fn roster() -> MatchPlayers {
    let mut m = MatchPlayers::new();
    m.add_player(PlayerId(0), ForceId(0), PlayerController::Human)
        .unwrap();
    m.add_player(PlayerId(1), ForceId(1), PlayerController::Human)
        .unwrap();
    m
}

fn space() -> FogSpace {
    FogSpace::new(Fixed::ZERO, Fixed::ZERO, fx(1), 8, 8).unwrap()
}

fn source(owner: u32, x: i32, z: i32, sight: i32, detect: i32) -> VisionSource {
    VisionSource {
        owner: PlayerId(owner),
        position: pos(x, z),
        sight_radius: fx(sight),
        detect_radius: fx(detect),
    }
}

#[test]
fn own_source_reveals_only_owner_grid() {
    let m = roster();
    let mut fog = PerPlayerFog::new(space(), &[PlayerId(0), PlayerId(1)]).unwrap();
    fog.reveal(&m, &[source(0, 4, 4, 2, 0)]).unwrap();
    let owner = fog.summary(PlayerId(0)).unwrap();
    let enemy = fog.summary(PlayerId(1)).unwrap();
    assert!(owner.visible > 0, "owner should see its own source area");
    assert_eq!(enemy.visible, 0, "enemy has no shared vision");
    assert_eq!(enemy.hidden, space().cell_count());
}

#[test]
fn shared_vision_lets_ally_see() {
    let mut m = roster();
    // Player 0 shares vision with player 1 (directed).
    m.set_stance(
        PlayerId(0),
        PlayerId(1),
        AllianceStance {
            allied: true,
            shared_vision: true,
            shared_control: false,
        },
    )
    .unwrap();
    let mut fog = PerPlayerFog::new(space(), &[PlayerId(0), PlayerId(1)]).unwrap();
    fog.reveal(&m, &[source(0, 4, 4, 2, 0)]).unwrap();
    assert!(fog.summary(PlayerId(1)).unwrap().visible > 0);
    // Reverse direction not shared -> if player 1 had a source, player 0 sees it
    // only if 1 shares; here 1 shares nothing, so a source of 1 stays private.
    let mut fog2 = PerPlayerFog::new(space(), &[PlayerId(0), PlayerId(1)]).unwrap();
    fog2.reveal(&m, &[source(1, 0, 0, 2, 0)]).unwrap();
    assert_eq!(fog2.summary(PlayerId(0)).unwrap().visible, 0);
}

#[test]
fn visible_decays_to_explored_when_source_leaves() {
    let m = roster();
    let mut fog = PerPlayerFog::new(space(), &[PlayerId(0)]).unwrap();
    fog.reveal(&m, &[source(0, 4, 4, 2, 0)]).unwrap();
    let lit = fog.summary(PlayerId(0)).unwrap().visible;
    assert!(lit > 0);
    // No sources this pass -> previously visible becomes explored, none visible.
    fog.reveal(&m, &[]).unwrap();
    let after = fog.summary(PlayerId(0)).unwrap();
    assert_eq!(after.visible, 0);
    assert_eq!(after.explored, lit);
}

#[test]
fn concealed_unit_needs_a_detector() {
    let m = roster();
    let fog = PerPlayerFog::new(space(), &[PlayerId(0), PlayerId(1)]).unwrap();
    let enemy_unit = FogUnit {
        owner: PlayerId(1),
        position: pos(4, 4),
        concealed: true,
    };
    // Sight but no detection -> concealed unit stays hidden.
    let sight_only = [source(0, 4, 4, 3, 0)];
    assert!(
        !fog.is_visible_to(&m, &sight_only, PlayerId(0), enemy_unit)
            .unwrap()
    );
    // Add detection radius covering it -> revealed.
    let with_detect = [source(0, 4, 4, 3, 3)];
    assert!(
        fog.is_visible_to(&m, &with_detect, PlayerId(0), enemy_unit)
            .unwrap()
    );
    // Non-concealed unit needs only sight.
    let plain = FogUnit {
        concealed: false,
        ..enemy_unit
    };
    assert!(
        fog.is_visible_to(&m, &sight_only, PlayerId(0), plain)
            .unwrap()
    );
}

#[test]
fn out_of_sight_unit_not_visible_and_own_always_visible() {
    let m = roster();
    let fog = PerPlayerFog::new(space(), &[PlayerId(0), PlayerId(1)]).unwrap();
    let far_enemy = FogUnit {
        owner: PlayerId(1),
        position: pos(0, 0),
        concealed: false,
    };
    let src = [source(0, 7, 7, 1, 0)];
    assert!(!fog.is_visible_to(&m, &src, PlayerId(0), far_enemy).unwrap());
    // Own unit is always visible regardless of sources.
    let own = FogUnit {
        owner: PlayerId(0),
        position: pos(0, 0),
        concealed: true,
    };
    assert!(fog.is_visible_to(&m, &[], PlayerId(0), own).unwrap());
}

#[test]
fn invalid_inputs_error_loudly() {
    let m = roster();
    let mut fog = PerPlayerFog::new(space(), &[PlayerId(0)]).unwrap();
    // Source owned by a non-roster player.
    assert!(fog.reveal(&m, &[source(9, 1, 1, 1, 0)]).is_err());
    // Cell out of bounds.
    assert!(fog.cell(PlayerId(0), 99, 0).is_err());
    // Query for a player with no grid.
    assert!(fog.summary(PlayerId(1)).is_err());
    // Bad grid space.
    assert!(FogSpace::new(Fixed::ZERO, Fixed::ZERO, fx(1), 0, 4).is_err());
    assert!(FogSpace::new(Fixed::ZERO, Fixed::ZERO, Fixed::ZERO, 4, 4).is_err());
}

#[test]
fn digest_is_change_sensitive() {
    let m = roster();
    let mut fog = PerPlayerFog::new(space(), &[PlayerId(0)]).unwrap();
    let before = fog.state_digest();
    fog.reveal(&m, &[source(0, 4, 4, 2, 0)]).unwrap();
    assert_ne!(before, fog.state_digest());
}
