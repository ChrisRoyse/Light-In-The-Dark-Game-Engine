use crate::{
    EngineError,
    math::FixedVec3,
    sim::{FixedTickSim, SimConfig},
    sim_order::{SimOrder, SimOrderKind, SimOrderQueue, SimOrderSource},
    sim_replay::{SIM_REPLAY_SCHEMA_VERSION, SimReplayRecord, SimSnapshot},
    sim_replay_player::{PlaybackSpeed, ReplayPlayer},
};

fn v(x: i32, y: i32, z: i32) -> FixedVec3 {
    FixedVec3::from_i32s(x, y, z)
}

/// A non-trivial moving-and-accelerating 40-tick replay used across the player
/// tests. Returns the record and its reference final hash.
fn sample_record() -> (SimReplayRecord, u64) {
    let config = SimConfig::new(64).unwrap();
    let mut sim = FixedTickSim::<2>::new(config, 0x83).unwrap();
    let a = sim.spawn_body(v(0, 0, 0), v(0, 0, 0), v(0, 0, 0)).unwrap();
    let b = sim.spawn_body(v(10, 0, 0), v(0, 0, 0), v(0, 0, 0)).unwrap();
    let initial = SimSnapshot::capture(&sim);
    let orders = vec![
        SimOrder::new(
            1,
            SimOrderSource::human(1),
            1,
            a,
            SimOrderKind::SetVelocity(v(64, 0, 0)),
        ),
        SimOrder::new(
            1,
            SimOrderSource::human(2),
            1,
            b,
            SimOrderKind::SetAcceleration(v(0, 32, 0)),
        ),
        SimOrder::new(
            20,
            SimOrderSource::lowered_agent(2),
            2,
            a,
            SimOrderKind::AddVelocity(v(0, 0, 16)),
        ),
    ];
    let mut queue = SimOrderQueue::<8>::default();
    for order in &orders {
        queue.enqueue(*order).unwrap();
    }
    let run_ticks = 40;
    let expected = queue.run_ticks(&mut sim, run_ticks).unwrap().state_hash;
    let record = SimReplayRecord {
        schema_version: SIM_REPLAY_SCHEMA_VERSION,
        initial_snapshot: initial,
        orders,
        run_ticks,
        expected_final_hash: expected,
    };
    (record, expected)
}

fn play_at(record: &SimReplayRecord, speed: PlaybackSpeed) -> u64 {
    let mut player = ReplayPlayer::<2, 8>::from_record(record).unwrap();
    player.set_speed(speed);
    player.run_to_completion().unwrap().state_hash
}

#[test]
fn playback_is_speed_invariant() {
    let (record, expected) = sample_record();
    for speed in PlaybackSpeed::ALL {
        assert_eq!(
            play_at(&record, speed),
            expected,
            "speed {} diverged",
            speed.label()
        );
    }
}

#[test]
fn half_speed_cadence_is_every_other_frame() {
    let (record, _) = sample_record();
    let mut player = ReplayPlayer::<2, 8>::from_record(&record).unwrap();
    player.set_speed(PlaybackSpeed::Half);
    let cadence: Vec<u64> = (0..6)
        .map(|_| player.advance_frame().unwrap().ticks_stepped)
        .collect();
    assert_eq!(cadence, vec![0, 1, 0, 1, 0, 1]);
}

#[test]
fn integer_speeds_batch_whole_ticks() {
    let (record, _) = sample_record();
    for (speed, per_frame) in [
        (PlaybackSpeed::One, 1),
        (PlaybackSpeed::Two, 2),
        (PlaybackSpeed::Four, 4),
        (PlaybackSpeed::Eight, 8),
    ] {
        let mut player = ReplayPlayer::<2, 8>::from_record(&record).unwrap();
        player.set_speed(speed);
        let stepped = player.advance_frame().unwrap().ticks_stepped;
        assert_eq!(stepped, per_frame, "speed {}", speed.label());
    }
}

#[test]
fn pause_freezes_the_sim_and_resume_reaches_same_hash() {
    let (record, expected) = sample_record();
    let mut player = ReplayPlayer::<2, 8>::from_record(&record).unwrap();
    player.set_speed(PlaybackSpeed::Four);
    // Advance a few frames, then pause and hold.
    player.advance_frame().unwrap();
    player.advance_frame().unwrap();
    let hash_before_pause = player.state_hash();
    let tick_before_pause = player.current_tick();
    player.set_paused(true);
    for _ in 0..10 {
        let report = player.advance_frame().unwrap();
        assert_eq!(report.ticks_stepped, 0);
        assert!(report.paused);
    }
    assert_eq!(player.state_hash(), hash_before_pause);
    assert_eq!(player.current_tick(), tick_before_pause);
    // Resume to completion -- identical final hash.
    player.set_paused(false);
    let final_hash = player.run_to_completion().unwrap().state_hash;
    assert_eq!(final_hash, expected);
}

#[test]
fn player_never_oversteps_recorded_ticks() {
    let (record, expected) = sample_record();
    let mut player = ReplayPlayer::<2, 8>::from_record(&record).unwrap();
    player.set_speed(PlaybackSpeed::Eight);
    let mut frames = 0;
    while !player.is_complete() {
        player.advance_frame().unwrap();
        frames += 1;
        assert!(frames < 100, "runaway playback");
    }
    assert_eq!(player.ticks_elapsed(), record.run_ticks);
    assert_eq!(player.current_tick(), record.run_ticks);
    assert_eq!(player.state_hash(), expected);
    // A frame past completion steps nothing.
    let report = player.advance_frame().unwrap();
    assert_eq!(report.ticks_stepped, 0);
    assert!(report.complete);
}

#[test]
fn bad_version_byte_is_refused_not_crashed() {
    let (mut record, _) = sample_record();
    record.schema_version = SIM_REPLAY_SCHEMA_VERSION + 9;
    match ReplayPlayer::<2, 8>::from_record(&record) {
        Err(EngineError::SerializedTypeMismatch { expected, actual }) => {
            assert!(expected.contains(&SIM_REPLAY_SCHEMA_VERSION.to_string()));
            assert!(actual.contains(&(SIM_REPLAY_SCHEMA_VERSION + 9).to_string()));
        }
        Ok(_) => panic!("expected version refusal, got Ok"),
        Err(other) => panic!("expected SerializedTypeMismatch, got {}", other.code()),
    }
}

#[test]
fn run_to_completion_while_paused_fails_loud() {
    let (record, _) = sample_record();
    let mut player = ReplayPlayer::<2, 8>::from_record(&record).unwrap();
    player.set_paused(true);
    match player.run_to_completion() {
        Err(EngineError::SerializationFailed { reason, .. }) => {
            assert!(reason.contains("paused"));
        }
        other => panic!("expected paused refusal, got {other:?}"),
    }
}

#[test]
fn tampered_expected_hash_is_caught_on_completion() {
    let (mut record, _) = sample_record();
    record.expected_final_hash ^= 0xDEAD_BEEF;
    let mut player = ReplayPlayer::<2, 8>::from_record(&record).unwrap();
    match player.run_to_completion() {
        Err(EngineError::SerializedFingerprintMismatch { .. }) => {}
        other => panic!("expected final-hash mismatch, got {other:?}"),
    }
}
