//! In-client replay playback engine: re-simulation with pause and tick-batched
//! speed control (#83).
//!
//! Playback is pure re-simulation of a recorded [`SimReplayRecord`] (map/project
//! ID + sim seed + ordered command stream). The player stores no game state
//! beyond the live deterministic sim it drives, so the final state hash is
//! independent of playback speed and of any pause/resume. Speed is expressed as
//! integer/rational TICK BATCHING per rendered frame -- never interpolation --
//! and pause means "stop feeding ticks", not a separate frozen buffer.

use crate::{
    EngineError,
    sim::{FixedTickSim, SimBodyState, SimRunReport},
    sim_order::SimOrderQueue,
    sim_replay::{SIM_REPLAY_SCHEMA_VERSION, SimReplayRecord, SimSnapshot},
};

/// Playback rate as a rational tick cadence per rendered frame.
///
/// `0.5x` advances 1 tick every 2 frames (cadence `[0,1,0,1,...]`); `1x..8x`
/// advance N ticks per frame. This is the spec's "tick batching (not
/// interpolation tricks)": the sim only ever takes whole ticks, so every speed
/// re-simulates the identical command stream and reaches the identical hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackSpeed {
    Half,
    One,
    Two,
    Four,
    Eight,
}

impl PlaybackSpeed {
    /// Every selectable speed, slowest to fastest.
    pub const ALL: [PlaybackSpeed; 5] = [
        PlaybackSpeed::Half,
        PlaybackSpeed::One,
        PlaybackSpeed::Two,
        PlaybackSpeed::Four,
        PlaybackSpeed::Eight,
    ];

    /// `(numerator, denominator)` ticks-per-frame. Denominator is always the
    /// frame count over which the numerator ticks are spread.
    pub const fn ratio(self) -> (u32, u32) {
        match self {
            PlaybackSpeed::Half => (1, 2),
            PlaybackSpeed::One => (1, 1),
            PlaybackSpeed::Two => (2, 1),
            PlaybackSpeed::Four => (4, 1),
            PlaybackSpeed::Eight => (8, 1),
        }
    }

    /// Human-facing label for the viewer HUD.
    pub const fn label(self) -> &'static str {
        match self {
            PlaybackSpeed::Half => "0.5x",
            PlaybackSpeed::One => "1x",
            PlaybackSpeed::Two => "2x",
            PlaybackSpeed::Four => "4x",
            PlaybackSpeed::Eight => "8x",
        }
    }
}

/// Result of advancing playback by a single rendered frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameReport {
    /// Zero-based index of this frame since playback began.
    pub frame_index: u64,
    /// Sim ticks stepped this frame (0 while paused or once complete).
    pub ticks_stepped: u64,
    /// Sim tick after this frame.
    pub tick: u64,
    /// Deterministic sim state hash after this frame.
    pub state_hash: u64,
    /// Whether the player was paused for this frame.
    pub paused: bool,
    /// Whether all recorded ticks have now been consumed.
    pub complete: bool,
}

/// Drives a fresh identical world over a decoded [`SimReplayRecord`].
pub struct ReplayPlayer<const MAX_BODIES: usize, const MAX_ORDERS: usize> {
    sim: FixedTickSim<MAX_BODIES>,
    queue: SimOrderQueue<MAX_ORDERS>,
    initial_hash: u64,
    expected_final_hash: u64,
    total_ticks: u64,
    ticks_elapsed: u64,
    frame_index: u64,
    speed: PlaybackSpeed,
    paused: bool,
    /// Fractional-tick accumulator for sub-1x speeds (the `[0,1,...]` cadence).
    accumulator: u32,
}

impl<const MAX_BODIES: usize, const MAX_ORDERS: usize> ReplayPlayer<MAX_BODIES, MAX_ORDERS> {
    /// Load a replay for playback. Refuses a record whose schema/version byte
    /// does not match this engine (fail-loud, no crash) -- the same guard
    /// [`SimReplayRecord::replay`] applies, surfaced up front so the viewer
    /// never opens an incompatible file.
    pub fn from_record(record: &SimReplayRecord) -> Result<Self, EngineError> {
        if record.schema_version != SIM_REPLAY_SCHEMA_VERSION {
            return Err(EngineError::SerializedTypeMismatch {
                expected: format!("SimReplayRecord/v{SIM_REPLAY_SCHEMA_VERSION}"),
                actual: format!("SimReplayRecord/v{}", record.schema_version),
            });
        }
        let sim = record.initial_snapshot.restore::<MAX_BODIES>()?;
        let mut queue = SimOrderQueue::<MAX_ORDERS>::default();
        for order in &record.orders {
            queue.enqueue(*order)?;
        }
        Ok(Self {
            initial_hash: record.initial_snapshot.state_hash,
            expected_final_hash: record.expected_final_hash,
            total_ticks: record.run_ticks,
            ticks_elapsed: 0,
            frame_index: 0,
            speed: PlaybackSpeed::One,
            paused: false,
            accumulator: 0,
            sim,
            queue,
        })
    }

    /// Current playback speed.
    pub const fn speed(&self) -> PlaybackSpeed {
        self.speed
    }

    /// Select a playback speed. Resets the sub-1x cadence accumulator so the new
    /// rate starts cleanly; it never skips or repeats a tick.
    pub fn set_speed(&mut self, speed: PlaybackSpeed) {
        self.speed = speed;
        self.accumulator = 0;
    }

    /// Whether feeding of ticks is currently stopped.
    pub const fn is_paused(&self) -> bool {
        self.paused
    }

    /// Stop or resume feeding ticks. Pausing steps zero ticks per frame; the sim
    /// is frozen, not buffered.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Flip the pause state.
    pub fn toggle_pause(&mut self) {
        self.paused = !self.paused;
    }

    /// Sim tick reached so far.
    pub const fn current_tick(&self) -> u64 {
        self.sim.tick()
    }

    /// Recorded ticks consumed so far.
    pub const fn ticks_elapsed(&self) -> u64 {
        self.ticks_elapsed
    }

    /// Recorded ticks not yet consumed.
    pub const fn remaining_ticks(&self) -> u64 {
        self.total_ticks - self.ticks_elapsed
    }

    /// Total recorded ticks in the replay.
    pub const fn total_ticks(&self) -> u64 {
        self.total_ticks
    }

    /// Whether every recorded tick has been consumed.
    pub const fn is_complete(&self) -> bool {
        self.ticks_elapsed >= self.total_ticks
    }

    /// State hash of the initial recorded snapshot.
    pub const fn initial_hash(&self) -> u64 {
        self.initial_hash
    }

    /// Final hash the recorded match ended on (the equality target).
    pub const fn expected_final_hash(&self) -> u64 {
        self.expected_final_hash
    }

    /// Live deterministic sim state hash.
    pub fn state_hash(&self) -> u64 {
        self.sim.state_hash()
    }

    /// Read-only view of the live bodies (for the fog/perspective presentation
    /// layer, which is pure client state and never mutates the sim).
    pub fn body_states(&self) -> impl Iterator<Item = SimBodyState> + '_ {
        self.sim.body_states()
    }

    /// Number of ticks the next non-paused frame would step at the current
    /// speed, before clamping to the remaining ticks. Pure preview: does not
    /// mutate the cadence accumulator.
    pub fn planned_ticks_this_frame(&self) -> u64 {
        if self.paused {
            return 0;
        }
        let (num, den) = self.speed.ratio();
        u64::from((self.accumulator + num) / den)
    }

    /// Advance playback by one rendered frame, stepping the batched number of
    /// ticks (0 while paused or once complete). Never oversteps the recorded
    /// tick count.
    pub fn advance_frame(&mut self) -> Result<FrameReport, EngineError> {
        let mut ticks_this_frame = 0_u64;
        if !self.paused && !self.is_complete() {
            let (num, den) = self.speed.ratio();
            self.accumulator += num;
            let whole = self.accumulator / den;
            self.accumulator %= den;
            let want = u64::from(whole).min(self.remaining_ticks());
            for _ in 0..want {
                self.queue.step(&mut self.sim)?;
                self.ticks_elapsed += 1;
                ticks_this_frame += 1;
            }
        }
        let report = FrameReport {
            frame_index: self.frame_index,
            ticks_stepped: ticks_this_frame,
            tick: self.sim.tick(),
            state_hash: self.sim.state_hash(),
            paused: self.paused,
            complete: self.is_complete(),
        };
        self.frame_index += 1;
        Ok(report)
    }

    /// Run frames at the current speed until every recorded tick is consumed,
    /// then verify the live final hash equals the recorded final hash. A paused
    /// player would never complete, so this fails loud if paused.
    pub fn run_to_completion(&mut self) -> Result<SimRunReport, EngineError> {
        if self.paused {
            return Err(EngineError::SerializationFailed {
                format: "sim-replay-player",
                reason: "run_to_completion called while paused (would never finish)".to_string(),
            });
        }
        let start_tick = self.sim.tick();
        while !self.is_complete() {
            self.advance_frame()?;
        }
        let final_hash = self.sim.state_hash();
        if final_hash != self.expected_final_hash {
            return Err(EngineError::SerializedFingerprintMismatch {
                expected: format!("{:016X}", self.expected_final_hash),
                actual: format!("{final_hash:016X}"),
            });
        }
        Ok(SimRunReport {
            start_tick,
            final_tick: self.sim.tick(),
            steps: self.ticks_elapsed,
            bodies_updated: 0,
            state_hash: final_hash,
        })
    }

    /// Capture the live sim as a snapshot (for checkpoint hash traces).
    pub fn snapshot(&self) -> SimSnapshot {
        SimSnapshot::capture(&self.sim)
    }
}
