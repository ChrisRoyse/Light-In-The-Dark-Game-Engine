//! Deterministic fixed-point simulation loop for replay/netplay and headless FSV.

use crate::{
    EngineError,
    math::{Fixed, FixedVec3},
};
use serde::{Deserialize, Serialize};

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimConfig {
    pub ticks_per_second: u32,
}

impl SimConfig {
    pub fn new(ticks_per_second: u32) -> Result<Self, EngineError> {
        if ticks_per_second == 0 {
            return Err(EngineError::SimInvalidConfig {
                field: "ticks_per_second".to_string(),
                reason: "must be non-zero".to_string(),
            });
        }
        Ok(Self { ticks_per_second })
    }

    pub fn fixed_delta(self) -> Result<Fixed, EngineError> {
        Fixed::from_ratio(1, i64::from(self.ticks_per_second))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimBodyId(u32);

impl SimBodyId {
    pub const fn index(self) -> u32 {
        self.0
    }

    pub const fn from_raw(index: u32) -> Self {
        Self(index)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimBody {
    pub id: SimBodyId,
    pub position: FixedVec3,
    pub velocity: FixedVec3,
    pub acceleration: FixedVec3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimBodyState {
    pub id: SimBodyId,
    pub position: FixedVec3,
    pub velocity: FixedVec3,
    pub acceleration: FixedVec3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimStepReport {
    pub tick: u64,
    pub bodies_updated: usize,
    pub state_hash: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimRunReport {
    pub start_tick: u64,
    pub final_tick: u64,
    pub steps: u64,
    pub bodies_updated: u64,
    pub state_hash: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    pub fn new(seed: u64) -> Self {
        let state = if seed == 0 {
            0x9e37_79b9_7f4a_7c15
        } else {
            seed
        };
        Self { state }
    }

    pub fn next_u32(&mut self) -> u32 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.state >> 32) as u32
    }

    pub fn next_fixed_unit(&mut self) -> Fixed {
        Fixed::from_raw(i64::from(self.next_u32()))
    }

    pub const fn state(self) -> u64 {
        self.state
    }

    pub const fn from_state(state: u64) -> Self {
        Self { state }
    }
}

pub struct FixedTickSim<const MAX_BODIES: usize> {
    config: SimConfig,
    fixed_delta: Fixed,
    tick: u64,
    next_body_id: u32,
    body_count: usize,
    bodies: Vec<Option<SimBody>>,
    rng: DeterministicRng,
}

impl<const MAX_BODIES: usize> FixedTickSim<MAX_BODIES> {
    pub fn new(config: SimConfig, seed: u64) -> Result<Self, EngineError> {
        let mut bodies = Vec::with_capacity(MAX_BODIES);
        bodies.resize(MAX_BODIES, None);
        Ok(Self {
            config,
            fixed_delta: config.fixed_delta()?,
            tick: 0,
            next_body_id: 0,
            body_count: 0,
            bodies,
            rng: DeterministicRng::new(seed),
        })
    }

    pub const fn config(&self) -> SimConfig {
        self.config
    }

    pub const fn fixed_delta(&self) -> Fixed {
        self.fixed_delta
    }

    pub const fn tick(&self) -> u64 {
        self.tick
    }

    pub const fn capacity(&self) -> usize {
        MAX_BODIES
    }

    pub const fn body_count(&self) -> usize {
        self.body_count
    }

    pub const fn rng_state(&self) -> u64 {
        self.rng.state()
    }

    pub fn spawn_body(
        &mut self,
        position: FixedVec3,
        velocity: FixedVec3,
        acceleration: FixedVec3,
    ) -> Result<SimBodyId, EngineError> {
        if self.body_count == MAX_BODIES {
            return Err(EngineError::SimCapacityExceeded {
                capacity: MAX_BODIES,
            });
        }
        let id = SimBodyId(self.next_body_id);
        self.next_body_id = self.next_body_id.checked_add(1).ok_or({
            EngineError::SimInvalidConfig {
                field: "body_id".to_string(),
                reason: "body id counter overflowed".to_string(),
            }
        })?;
        let body = SimBody {
            id,
            position,
            velocity,
            acceleration,
        };
        for slot in &mut self.bodies {
            if slot.is_none() {
                *slot = Some(body);
                self.body_count += 1;
                return Ok(id);
            }
        }
        Err(EngineError::SimCapacityExceeded {
            capacity: MAX_BODIES,
        })
    }

    pub fn from_snapshot_parts(
        config: SimConfig,
        tick: u64,
        next_body_id: u32,
        rng_state: u64,
        bodies: &[SimBodyState],
    ) -> Result<Self, EngineError> {
        if bodies.len() > MAX_BODIES {
            return Err(EngineError::SimCapacityExceeded {
                capacity: MAX_BODIES,
            });
        }
        let mut sim = Self::new(config, 1)?;
        sim.tick = tick;
        sim.next_body_id = next_body_id;
        sim.rng = DeterministicRng::from_state(rng_state);
        for body in bodies {
            if body.id.index() >= next_body_id {
                return Err(EngineError::SimInvalidConfig {
                    field: "next_body_id".to_string(),
                    reason: "must be greater than every restored body id".to_string(),
                });
            }
            for slot in &mut sim.bodies {
                if slot.is_none() {
                    *slot = Some(SimBody {
                        id: body.id,
                        position: body.position,
                        velocity: body.velocity,
                        acceleration: body.acceleration,
                    });
                    sim.body_count += 1;
                    break;
                }
            }
        }
        Ok(sim)
    }

    pub fn body_state(&self, id: SimBodyId) -> Option<SimBodyState> {
        self.bodies
            .iter()
            .flatten()
            .find(|body| body.id == id)
            .map(|body| SimBodyState {
                id: body.id,
                position: body.position,
                velocity: body.velocity,
                acceleration: body.acceleration,
            })
    }

    pub fn body_states(&self) -> impl Iterator<Item = SimBodyState> + '_ {
        self.bodies.iter().flatten().map(|body| SimBodyState {
            id: body.id,
            position: body.position,
            velocity: body.velocity,
            acceleration: body.acceleration,
        })
    }

    pub fn set_body_velocity(
        &mut self,
        id: SimBodyId,
        velocity: FixedVec3,
    ) -> Result<(), EngineError> {
        self.body_mut(id).map(|body| {
            body.velocity = velocity;
        })
    }

    pub fn set_body_acceleration(
        &mut self,
        id: SimBodyId,
        acceleration: FixedVec3,
    ) -> Result<(), EngineError> {
        self.body_mut(id).map(|body| {
            body.acceleration = acceleration;
        })
    }

    pub fn add_body_velocity(
        &mut self,
        id: SimBodyId,
        delta: FixedVec3,
    ) -> Result<(), EngineError> {
        let body = self.body_mut(id)?;
        body.velocity = body.velocity.checked_add(delta)?;
        Ok(())
    }

    pub fn step(&mut self) -> Result<SimStepReport, EngineError> {
        self.tick = self
            .tick
            .checked_add(1)
            .ok_or(EngineError::SimTickOverflow)?;
        let mut updated = 0;
        for slot in &mut self.bodies {
            let Some(body) = slot else {
                continue;
            };
            body.velocity = body
                .velocity
                .checked_add(body.acceleration.checked_mul_scalar(self.fixed_delta)?)?;
            body.position = body
                .position
                .checked_add(body.velocity.checked_mul_scalar(self.fixed_delta)?)?;
            updated += 1;
        }
        Ok(SimStepReport {
            tick: self.tick,
            bodies_updated: updated,
            state_hash: self.state_hash(),
        })
    }

    pub fn run_ticks(&mut self, ticks: u64) -> Result<SimRunReport, EngineError> {
        let start_tick = self.tick;
        let mut bodies_updated = 0_u64;
        for _ in 0..ticks {
            bodies_updated = bodies_updated
                .checked_add(self.step()?.bodies_updated as u64)
                .ok_or(EngineError::SimTickOverflow)?;
        }
        Ok(SimRunReport {
            start_tick,
            final_tick: self.tick,
            steps: ticks,
            bodies_updated,
            state_hash: self.state_hash(),
        })
    }

    pub fn run_until(
        &mut self,
        max_ticks: u64,
        mut predicate: impl FnMut(&Self) -> bool,
    ) -> Result<SimRunReport, EngineError> {
        let start_tick = self.tick;
        let mut bodies_updated = 0_u64;
        let mut steps = 0_u64;
        while steps < max_ticks && !predicate(self) {
            let report = self.step()?;
            bodies_updated = bodies_updated
                .checked_add(report.bodies_updated as u64)
                .ok_or(EngineError::SimTickOverflow)?;
            steps += 1;
        }
        Ok(SimRunReport {
            start_tick,
            final_tick: self.tick,
            steps,
            bodies_updated,
            state_hash: self.state_hash(),
        })
    }

    pub fn state_hash(&self) -> u64 {
        let mut hash = FNV_OFFSET;
        hash = hash_u64(hash, self.tick);
        hash = hash_u64(hash, u64::from(self.config.ticks_per_second));
        hash = hash_u64(hash, self.rng.state());
        hash = hash_u64(hash, self.body_count as u64);
        for body in self.bodies.iter().flatten() {
            hash = hash_u64(hash, u64::from(body.id.index()));
            hash = hash_vec3(hash, body.position);
            hash = hash_vec3(hash, body.velocity);
            hash = hash_vec3(hash, body.acceleration);
        }
        hash
    }

    fn body_mut(&mut self, id: SimBodyId) -> Result<&mut SimBody, EngineError> {
        self.bodies
            .iter_mut()
            .flatten()
            .find(|body| body.id == id)
            .ok_or(EngineError::SimBodyMissing { id: id.index() })
    }
}

fn hash_vec3(mut hash: u64, value: FixedVec3) -> u64 {
    hash = hash_i64(hash, value.x.raw());
    hash = hash_i64(hash, value.y.raw());
    hash_i64(hash, value.z.raw())
}

fn hash_i64(hash: u64, value: i64) -> u64 {
    hash_u64(hash, value as u64)
}

fn hash_u64(mut hash: u64, value: u64) -> u64 {
    for byte in value.to_le_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}
