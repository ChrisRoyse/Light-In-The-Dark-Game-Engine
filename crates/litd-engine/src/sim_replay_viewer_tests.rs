use crate::{
    EngineError,
    math::FixedVec3,
    sim::{FixedTickSim, SimBodyState, SimConfig},
    sim_replay_viewer::{FogModel, FreeCamera, ViewerAction, ViewerKeymap, ViewerPerspective},
};

fn v(x: i32, y: i32, z: i32) -> FixedVec3 {
    FixedVec3::from_i32s(x, y, z)
}

/// Two owned bodies far apart so player fog is non-trivial: player 1 owns body 0,
/// player 2 owns body 1, vision radius small enough that neither sees the other.
fn two_player_world() -> (Vec<SimBodyState>, FogModel) {
    let mut sim = FixedTickSim::<2>::new(SimConfig::new(64).unwrap(), 7).unwrap();
    let a = sim.spawn_body(v(0, 0, 0), v(0, 0, 0), v(0, 0, 0)).unwrap();
    let b = sim
        .spawn_body(v(1000, 0, 0), v(0, 0, 0), v(0, 0, 0))
        .unwrap();
    let bodies: Vec<SimBodyState> = sim.body_states().collect();
    // Vision radius in raw fixed units; positions above are far past it.
    let fog = FogModel::new(vec![(a, 1), (b, 2)], 64).unwrap();
    (bodies, fog)
}

#[test]
fn observer_sees_everything() {
    let (bodies, fog) = two_player_world();
    let pres = fog
        .presentation(ViewerPerspective::Observer, &bodies)
        .unwrap();
    assert_eq!(pres.visible.len(), 2);
    assert!(pres.hidden.is_empty());
}

#[test]
fn each_player_sees_only_its_own_when_out_of_vision() {
    let (bodies, fog) = two_player_world();
    let p1 = fog
        .presentation(ViewerPerspective::Player(1), &bodies)
        .unwrap();
    let p2 = fog
        .presentation(ViewerPerspective::Player(2), &bodies)
        .unwrap();
    assert_eq!(p1.visible.len(), 1);
    assert_eq!(p1.hidden.len(), 1);
    assert_eq!(p2.visible.len(), 1);
    assert_eq!(p2.hidden.len(), 1);
    // The two players see disjoint sets -- fog genuinely differs.
    assert_ne!(p1.digest, p2.digest);
    assert_ne!(p1.visible, p2.visible);
}

#[test]
fn vision_radius_reveals_nearby_enemy() {
    // Move body 1 within vision radius of player 1's body 0.
    let mut sim = FixedTickSim::<2>::new(SimConfig::new(64).unwrap(), 7).unwrap();
    let a = sim.spawn_body(v(0, 0, 0), v(0, 0, 0), v(0, 0, 0)).unwrap();
    let b = sim.spawn_body(v(10, 0, 0), v(0, 0, 0), v(0, 0, 0)).unwrap();
    let bodies: Vec<SimBodyState> = sim.body_states().collect();
    // Radius large enough to cover the 10-unit gap (raw units squared).
    let fog = FogModel::new(vec![(a, 1), (b, 2)], 1_000_000).unwrap();
    let p1 = fog
        .presentation(ViewerPerspective::Player(1), &bodies)
        .unwrap();
    assert_eq!(p1.visible.len(), 2, "enemy within vision should be revealed");
}

#[test]
fn negative_vision_radius_is_refused() {
    match FogModel::new(vec![], -5) {
        Err(EngineError::SimInvalidConfig { field, .. }) => assert_eq!(field, "vision_radius"),
        other => panic!("expected refusal, got {other:?}"),
    }
}

#[test]
fn free_camera_is_pure_client_state() {
    let mut cam = FreeCamera::default();
    cam.pan(v(5, 6, 7)).unwrap();
    cam.rotate(100, -50);
    assert_eq!(cam.position, v(5, 6, 7));
    assert_eq!(cam.yaw_raw, 100);
    assert_eq!(cam.pitch_raw, -50);
    cam.reset();
    assert_eq!(cam, FreeCamera::default());
}

#[test]
fn viewer_keymap_is_its_own_context() {
    let keymap = ViewerKeymap::default();
    assert_eq!(keymap.resolve("Space"), Some(ViewerAction::TogglePause));
    assert_eq!(keymap.resolve("Tab"), Some(ViewerAction::CyclePerspective));
    assert_eq!(keymap.resolve("]"), Some(ViewerAction::SpeedUp));
    // An unbound key resolves to nothing -- no leakage into sim input.
    assert_eq!(keymap.resolve("F13"), None);
    assert!(!keymap.is_empty());
}
