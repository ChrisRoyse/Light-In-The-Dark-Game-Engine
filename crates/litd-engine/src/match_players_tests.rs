use super::*;

fn roster() -> MatchPlayers {
    let mut m = MatchPlayers::new();
    m.add_player(PlayerId(0), ForceId(0), PlayerController::Human)
        .unwrap();
    m.add_player(PlayerId(1), ForceId(0), PlayerController::Computer)
        .unwrap();
    m.add_player(PlayerId(2), ForceId(1), PlayerController::Human)
        .unwrap();
    m
}

#[test]
fn duplicate_player_id_rejected() {
    let mut m = roster();
    let err = m
        .add_player(PlayerId(1), ForceId(3), PlayerController::Human)
        .unwrap_err();
    assert!(matches!(err, EngineError::MatchInvalid { .. }));
}

#[test]
fn force_defaults_ally_same_force_only() {
    let mut m = roster();
    m.apply_force_defaults();
    // Same force -> mutually allied with shared vision.
    assert!(m.are_mutually_allied(PlayerId(0), PlayerId(1)));
    assert!(m.shares_vision(PlayerId(0), PlayerId(1)));
    assert!(!m.shares_control(PlayerId(0), PlayerId(1)));
    // Cross force -> enemies by default.
    assert!(!m.are_mutually_allied(PlayerId(0), PlayerId(2)));
    assert!(!m.shares_vision(PlayerId(0), PlayerId(2)));
}

#[test]
fn stance_is_directed() {
    let mut m = roster();
    // Player 2 grants vision to player 0, one-directional.
    m.set_stance(
        PlayerId(2),
        PlayerId(0),
        AllianceStance {
            allied: true,
            shared_vision: true,
            shared_control: false,
        },
    )
    .unwrap();
    assert!(m.shares_vision(PlayerId(2), PlayerId(0)));
    assert!(!m.shares_vision(PlayerId(0), PlayerId(2)));
    // One-sided alliance is not mutual.
    assert!(!m.are_mutually_allied(PlayerId(0), PlayerId(2)));
}

#[test]
fn self_stance_and_unknown_rejected() {
    let mut m = roster();
    assert!(
        m.set_stance(PlayerId(0), PlayerId(0), AllianceStance::TEAM)
            .is_err()
    );
    assert!(
        m.set_stance(PlayerId(0), PlayerId(9), AllianceStance::TEAM)
            .is_err()
    );
    // Self stance query is fully allied.
    let s = m.stance(PlayerId(0), PlayerId(0));
    assert!(s.allied && s.shared_vision && s.shared_control);
}

#[test]
fn vision_donors_includes_self_and_sharers() {
    let mut m = roster();
    m.apply_force_defaults();
    // Player 0's donors: self (0) + teammate 1 (shares vision), not enemy 2.
    let donors = m.vision_donors(PlayerId(0));
    assert_eq!(donors, vec![PlayerId(0), PlayerId(1)]);
    // Enemy 2 grants vision to 0 -> now a donor too.
    m.set_stance(
        PlayerId(2),
        PlayerId(0),
        AllianceStance {
            allied: false,
            shared_vision: true,
            shared_control: false,
        },
    )
    .unwrap();
    assert_eq!(
        m.vision_donors(PlayerId(0)),
        vec![PlayerId(0), PlayerId(1), PlayerId(2)]
    );
}

#[test]
fn forces_and_members_sorted() {
    let m = roster();
    assert_eq!(m.forces(), vec![ForceId(0), ForceId(1)]);
    assert_eq!(m.force_members(ForceId(0)), vec![PlayerId(0), PlayerId(1)]);
    assert_eq!(m.force_members(ForceId(1)), vec![PlayerId(2)]);
}

#[test]
fn status_transitions_and_competing() {
    let mut m = roster();
    assert!(m.player(PlayerId(0)).unwrap().is_competing());
    m.set_status(PlayerId(0), PlayerStatus::Defeated).unwrap();
    assert!(!m.player(PlayerId(0)).unwrap().is_competing());
    // Neutral never competes.
    m.add_player(PlayerId(5), ForceId(9), PlayerController::Neutral)
        .unwrap();
    assert!(!m.player(PlayerId(5)).unwrap().is_competing());
}

#[test]
fn digest_is_order_independent_and_change_sensitive() {
    let mut a = MatchPlayers::new();
    a.add_player(PlayerId(2), ForceId(1), PlayerController::Human)
        .unwrap();
    a.add_player(PlayerId(0), ForceId(0), PlayerController::Human)
        .unwrap();
    let mut b = MatchPlayers::new();
    b.add_player(PlayerId(0), ForceId(0), PlayerController::Human)
        .unwrap();
    b.add_player(PlayerId(2), ForceId(1), PlayerController::Human)
        .unwrap();
    // Same content, different insertion order -> identical digest.
    assert_eq!(a.state_digest(), b.state_digest());
    // A stance change perturbs the digest.
    let before = a.state_digest();
    a.set_stance(PlayerId(0), PlayerId(2), AllianceStance::TEAM)
        .unwrap();
    assert_ne!(before, a.state_digest());
}
