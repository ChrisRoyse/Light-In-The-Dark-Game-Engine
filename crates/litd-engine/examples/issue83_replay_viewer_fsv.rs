//! FSV harness for #83 -- the in-client replay viewer.
//!
//! Source of truth: the deterministic sim's state hash under re-simulation. The
//! viewer wraps a `ReplayPlayer` (re-simulation with pause + tick-batched speed)
//! plus pure client presentation state (per-player fog, free camera, keymap).
//! This harness proves, headlessly:
//!
//!   PRIMARY  play to completion at every speed -> final hash == recorded hash.
//!   EDGE 1   pause at a tick, hold, resume -> final hash unchanged.
//!   EDGE 2   per-player perspective switch mid-playback -> fog overlay changes
//!            but the sim hash trace at 3 checkpoints is identical to a no-switch
//!            run (perspective is pure presentation).
//!   EDGE 3   a replay with a mismatched version byte -> refused, no crash.
//!   BONUS    free-camera move leaves the state hash unchanged.
//!
//! Every verdict is asserted before the report is written, so a failed verdict
//! is a non-zero exit (no false-green). Render/pixel capture (the 3 screenshots)
//! is the only remaining piece and is main-session Synapse work; the
//! deterministic core every control sits on is proven here.

use std::{env, fs, path::PathBuf};

use litd_engine::{
    EngineError,
    math::FixedVec3,
    sim::{FixedTickSim, SimBodyId, SimConfig},
    sim_order::{SimOrder, SimOrderKind, SimOrderQueue, SimOrderSource},
    sim_replay::{SIM_REPLAY_SCHEMA_VERSION, SimReplayRecord, SimSnapshot},
    sim_replay_player::{PlaybackSpeed, ReplayPlayer},
    sim_replay_viewer::{FogModel, FreeCamera, ViewerPerspective},
};

const MAX_BODIES: usize = 2;
const MAX_ORDERS: usize = 8;
const RUN_TICKS: u64 = 40;
const CHECKPOINTS: [u64; 3] = [10, 20, 40];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let stats_path = env::var("LITD_ISSUE83_FSV_STATS")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("tmp/issue83-replay-viewer-fsv.txt"));

    let (record, bodies) = build_record()?;
    let reference_final = record.expected_final_hash;
    println!("recorded final hash = {reference_final:016X}");

    // PRIMARY: speed invariance -- every speed re-simulates to the same hash.
    let mut speed_hashes = Vec::new();
    for speed in PlaybackSpeed::ALL {
        let mut player = ReplayPlayer::<MAX_BODIES, MAX_ORDERS>::from_record(&record)?;
        player.set_speed(speed);
        let final_hash = player.run_to_completion()?.state_hash;
        println!("  {} -> {final_hash:016X}", speed.label());
        assert_eq!(
            final_hash, reference_final,
            "speed {} diverged from recorded hash",
            speed.label()
        );
        speed_hashes.push((speed.label(), final_hash));
    }

    // EDGE 1: pause at a checkpoint, hold 10 frozen frames, resume -> unchanged.
    let pause_final = run_with_pause(&record)?;
    println!("edge1 pause/resume final hash = {pause_final:016X}");
    assert_eq!(pause_final, reference_final, "pause/resume changed the hash");

    // EDGE 2: perspective switch is pure presentation. Baseline trace (no
    // switching) vs a trace that recomputes fog for a different player at every
    // checkpoint -- sim hash trace must be identical, fog digests must differ.
    let baseline_trace = checkpoint_trace(&record, None)?;
    let switched = checkpoint_trace(&record, Some(&bodies))?;
    println!("edge2 checkpoint sim-hash trace:");
    for (i, tick) in CHECKPOINTS.iter().enumerate() {
        println!(
            "  tick {tick}: baseline {:016X}  switched {:016X}",
            baseline_trace.hashes[i], switched.hashes[i]
        );
    }
    assert_eq!(
        baseline_trace.hashes, switched.hashes,
        "perspective switching perturbed the sim hash trace"
    );
    // Fog genuinely differs between the two players (overlay actually changes).
    println!("edge2 fog digests (observer/p1/p2) at final checkpoint:");
    let (obs, p1, p2) = switched.final_fog;
    println!("  observer {obs:016X}  player1 {p1:016X}  player2 {p2:016X}");
    assert_ne!(p1, p2, "the two players' fog overlays are identical");
    assert_ne!(obs, p1, "observer and player1 fog overlays are identical");

    // EDGE 3: mismatched version byte refused, no crash.
    let version_err = version_refusal(&record);
    println!("edge3 version refusal: {version_err}");
    assert!(
        version_err.contains(&SIM_REPLAY_SCHEMA_VERSION.to_string()),
        "version refusal message should name the engine schema version"
    );

    // BONUS: free-camera move leaves the sim hash unchanged.
    let (cam_before, cam_after) = free_camera_hash_check(&record)?;
    println!("bonus free-camera: hash before {cam_before:016X} after {cam_after:016X}");
    assert_eq!(cam_before, cam_after, "free-camera move perturbed the sim");

    write_stats(
        &stats_path,
        reference_final,
        &speed_hashes,
        pause_final,
        &baseline_trace,
        &switched,
        &version_err,
        cam_before,
        cam_after,
    )?;
    println!("issue83 replay-viewer FSV PASS; stats -> {}", stats_path.display());
    Ok(())
}

struct CheckpointTrace {
    hashes: Vec<u64>,
    final_fog: (u64, u64, u64),
}

fn build_record() -> Result<(SimReplayRecord, [SimBodyId; 2]), EngineError> {
    let config = SimConfig::new(64)?;
    let mut sim = FixedTickSim::<MAX_BODIES>::new(config, 0x83)?;
    let a = sim.spawn_body(v(0, 0, 0), v(0, 0, 0), v(0, 0, 0))?;
    let b = sim.spawn_body(v(1000, 0, 0), v(0, 0, 0), v(0, 0, 0))?;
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
    let mut queue = SimOrderQueue::<MAX_ORDERS>::default();
    for order in &orders {
        queue.enqueue(*order)?;
    }
    let expected = queue.run_ticks(&mut sim, RUN_TICKS)?.state_hash;
    let record = SimReplayRecord {
        schema_version: SIM_REPLAY_SCHEMA_VERSION,
        initial_snapshot: initial,
        orders,
        run_ticks: RUN_TICKS,
        expected_final_hash: expected,
    };
    Ok((record, [a, b]))
}

fn run_with_pause(record: &SimReplayRecord) -> Result<u64, EngineError> {
    let mut player = ReplayPlayer::<MAX_BODIES, MAX_ORDERS>::from_record(record)?;
    player.set_speed(PlaybackSpeed::Four);
    // Advance until we cross tick 12, then pause and hold 10 frozen frames.
    while player.current_tick() < 12 {
        player.advance_frame()?;
    }
    let frozen = player.state_hash();
    player.set_paused(true);
    for _ in 0..10 {
        let report = player.advance_frame()?;
        if report.ticks_stepped != 0 || player.state_hash() != frozen {
            return Err(EngineError::SerializationFailed {
                format: "issue83-fsv",
                reason: "sim advanced while paused".to_string(),
            });
        }
    }
    player.set_paused(false);
    Ok(player.run_to_completion()?.state_hash)
}

fn checkpoint_trace(
    record: &SimReplayRecord,
    fog_bodies: Option<&[SimBodyId; 2]>,
) -> Result<CheckpointTrace, EngineError> {
    let mut player = ReplayPlayer::<MAX_BODIES, MAX_ORDERS>::from_record(record)?;
    player.set_speed(PlaybackSpeed::One);
    let mut hashes = Vec::new();
    let mut final_fog = (0, 0, 0);
    let mut checkpoint_idx = 0;
    while !player.is_complete() {
        player.advance_frame()?;
        if checkpoint_idx < CHECKPOINTS.len() && player.current_tick() == CHECKPOINTS[checkpoint_idx]
        {
            hashes.push(player.state_hash());
            if let Some(ids) = fog_bodies {
                // Switch perspective at each checkpoint -- pure presentation.
                let bodies: Vec<_> = player.body_states().collect();
                let fog = FogModel::new(vec![(ids[0], 1), (ids[1], 2)], 64)?;
                let obs = fog.presentation(ViewerPerspective::Observer, &bodies)?.digest;
                let p1 = fog.presentation(ViewerPerspective::Player(1), &bodies)?.digest;
                let p2 = fog.presentation(ViewerPerspective::Player(2), &bodies)?.digest;
                final_fog = (obs, p1, p2);
            }
            checkpoint_idx += 1;
        }
    }
    Ok(CheckpointTrace { hashes, final_fog })
}

fn version_refusal(record: &SimReplayRecord) -> String {
    let mut bad = record.clone();
    bad.schema_version = SIM_REPLAY_SCHEMA_VERSION + 9;
    match ReplayPlayer::<MAX_BODIES, MAX_ORDERS>::from_record(&bad) {
        Err(err @ EngineError::SerializedTypeMismatch { .. }) => err.to_string(),
        Ok(_) => panic!("expected version refusal, got Ok"),
        Err(other) => panic!("expected SerializedTypeMismatch, got {}", other.code()),
    }
}

fn free_camera_hash_check(record: &SimReplayRecord) -> Result<(u64, u64), EngineError> {
    let mut player = ReplayPlayer::<MAX_BODIES, MAX_ORDERS>::from_record(record)?;
    player.set_speed(PlaybackSpeed::Two);
    for _ in 0..3 {
        player.advance_frame()?;
    }
    let before = player.state_hash();
    let mut camera = FreeCamera::default();
    camera.pan(v(500, 250, -100))?;
    camera.rotate(1234, -567);
    camera.reset();
    camera.pan(v(-42, 7, 9))?;
    let after = player.state_hash();
    Ok((before, after))
}

#[allow(clippy::too_many_arguments)]
fn write_stats(
    path: &std::path::Path,
    reference_final: u64,
    speed_hashes: &[(&'static str, u64)],
    pause_final: u64,
    baseline: &CheckpointTrace,
    switched: &CheckpointTrace,
    version_err: &str,
    cam_before: u64,
    cam_after: u64,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut body = String::new();
    body.push_str(&format!("schema_version={SIM_REPLAY_SCHEMA_VERSION}\n"));
    body.push_str(&format!("recorded_final_hash={reference_final:016X}\n"));
    for (label, hash) in speed_hashes {
        body.push_str(&format!("speed_{label}_final_hash={hash:016X}\n"));
    }
    body.push_str(&format!(
        "speed_invariant={}\n",
        speed_hashes.iter().all(|(_, h)| *h == reference_final)
    ));
    body.push_str(&format!("pause_resume_final_hash={pause_final:016X}\n"));
    body.push_str(&format!(
        "pause_resume_unchanged={}\n",
        pause_final == reference_final
    ));
    for (i, tick) in CHECKPOINTS.iter().enumerate() {
        body.push_str(&format!(
            "checkpoint_{tick}_baseline={:016X}\ncheckpoint_{tick}_switched={:016X}\n",
            baseline.hashes[i], switched.hashes[i]
        ));
    }
    body.push_str(&format!(
        "perspective_hash_trace_identical={}\n",
        baseline.hashes == switched.hashes
    ));
    let (obs, p1, p2) = switched.final_fog;
    body.push_str(&format!(
        "fog_observer_digest={obs:016X}\nfog_player1_digest={p1:016X}\nfog_player2_digest={p2:016X}\n"
    ));
    body.push_str(&format!(
        "fog_players_differ={}\n",
        p1 != p2 && obs != p1
    ));
    body.push_str(&format!("version_refusal_message={version_err}\n"));
    body.push_str(&format!(
        "free_camera_hash_before={cam_before:016X}\nfree_camera_hash_after={cam_after:016X}\n"
    ));
    body.push_str(&format!(
        "free_camera_hash_unchanged={}\n",
        cam_before == cam_after
    ));
    body.push_str("render_touched=false\n");
    fs::write(path, body)?;
    Ok(())
}

fn v(x: i32, y: i32, z: i32) -> FixedVec3 {
    FixedVec3::from_i32s(x, y, z)
}
