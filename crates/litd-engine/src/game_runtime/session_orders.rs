//! #1843: the deterministic order surface for [`super::MatchRuntimeSession`].
//!
//! Every session mutation is a [`SessionOrder`]. Applying one records it in the session's
//! replay log and dispatches it to the owning subsystem. `Tick` is itself an order, so the
//! whole match -- economy ticks, day/night advance, fog recompute, HUD step -- is fully
//! reconstructable by replaying the order stream (the save/load + two-execution replay
//! determinism spine, #85).

use serde::{Deserialize, Serialize};

use crate::math::{Fixed, FixedVec3};

use super::super::groups::UnitOrder;
use super::super::players::AllianceState;
use super::super::structures::RallyPoint;
use super::GameRuntimeError;
use super::MatchRuntimeSession;

/// One deterministic session mutation. Serde-derived so the applied stream persists in a
/// [`super::SessionSave`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionOrder {
    /// Spawn a harvesting worker on a resource node (#1785).
    AddWorker { worker_id: u32, node_id: String },
    /// Place a structure at a grid cell; the deterministic instance id is `n`th placed.
    PlaceStructure { struct_id: String, x: i32, z: i32 },
    /// Point a completed structure's rally at a cell or a live unit body (#1843 rally fix).
    SetRally { instance_id: u32, rally: RallyPoint },
    /// Queue a unit for training on a completed structure (#1785).
    TrainUnit { instance_id: u32, unit_id: String },
    /// Directly grant a resource balance (trigger API, #837).
    GrantResource { key: String, amount: u64 },
    /// Change an alliance (#836). `ally=true` -> `Ally`, else `Enemy`. Shared-vision flips
    /// what the fog system reveals across the pair on the next recompute.
    SetAlliance {
        from: u8,
        to: u8,
        ally: bool,
        shared_vision: bool,
        shared_control: bool,
    },
    /// Move a field unit to a new cell; fog updates for it on the next `Tick` (#847).
    MoveFieldUnit {
        field_id: u32,
        cell_x: i32,
        cell_z: i32,
    },
    /// Add a match unit to a player's persistent named group (#851).
    AddToGroup { player: u8, unit: u32 },
    /// Replace a player's selection (#851).
    SelectUnits { player: u8, units: Vec<u32> },
    /// Issue a point-target move order to a set of units (#851). Validated against each
    /// unit's lowered capabilities + ownership.
    IssueMove {
        player: u8,
        units: Vec<u32>,
        ability: u16,
        x: i32,
        z: i32,
        queued: bool,
    },
    /// Destroy a match unit/structure, flipping victory/defeat in melee (#838).
    DestroyUnit { unit: u32 },
    /// Set the day/night position within the current day (#848 env order).
    SetTimeOfDay { tick_in_day: u64 },
    /// Start a deterministic HUD countdown timer (#841/#1851). Timer ids are
    /// assigned sequentially by the timer set, so identical order streams produce
    /// identical ids. Expiries feed the trigger evaluator's event stream.
    StartTimer { one_shot: bool, period_ticks: u64 },
    /// Fire a victory custom-condition trigger (#838/#1851), then re-evaluate
    /// victory. The `fire_trigger` trigger action dispatches this internally.
    FireTrigger { trigger: u32 },
    /// Advance the whole runtime one deterministic tick.
    Tick,
}

/// The per-order outcome the host/FSV observes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionStepReport {
    pub applied_tick: u64,
    pub combined_state_hash: u64,
    pub is_night: bool,
    pub sight_radius_input_mm: u32,
}

impl MatchRuntimeSession {
    /// Apply one order: dispatch it to the owning subsystem, then record it in the replay
    /// log. A rejected order fails loud (typed) and mutates nothing it had not already
    /// committed in the subsystem call.
    pub fn apply(&mut self, order: SessionOrder) -> Result<SessionStepReport, GameRuntimeError> {
        self.dispatch(&order)?;
        self.order_log.push(order);
        Ok(self.step_report())
    }

    fn step_report(&self) -> SessionStepReport {
        SessionStepReport {
            applied_tick: self.applied_tick(),
            combined_state_hash: self.combined_state_hash(),
            is_night: self.time_of_day().is_night(),
            sight_radius_input_mm: self.time_of_day().sight_radius_input_mm(),
        }
    }

    pub(super) fn dispatch(&mut self, order: &SessionOrder) -> Result<(), GameRuntimeError> {
        match order {
            SessionOrder::AddWorker { worker_id, node_id } => {
                self.economy.add_worker(*worker_id, node_id)?;
            }
            SessionOrder::PlaceStructure { struct_id, x, z } => {
                self.economy.place_structure(struct_id, *x, *z)?;
            }
            SessionOrder::SetRally { instance_id, rally } => {
                self.economy.set_rally(*instance_id, *rally)?;
            }
            SessionOrder::TrainUnit {
                instance_id,
                unit_id,
            } => {
                self.economy.train_unit(*instance_id, unit_id)?;
            }
            SessionOrder::GrantResource { key, amount } => {
                self.economy.grant(key, *amount)?;
            }
            SessionOrder::SetAlliance {
                from,
                to,
                ally,
                shared_vision,
                shared_control,
            } => {
                let state = if *ally {
                    AllianceState::Ally
                } else {
                    AllianceState::Enemy
                };
                self.match_state.set_alliance(
                    *from,
                    *to,
                    state,
                    *shared_vision,
                    *shared_control,
                )?;
            }
            SessionOrder::MoveFieldUnit {
                field_id,
                cell_x,
                cell_z,
            } => {
                self.move_field_unit(*field_id, *cell_x, *cell_z)?;
            }
            SessionOrder::AddToGroup { player, unit } => {
                self.match_state.add_to_group(*player, *unit)?;
            }
            SessionOrder::SelectUnits { player, units } => {
                self.match_state.select(*player, units)?;
            }
            SessionOrder::IssueMove {
                player,
                units,
                ability,
                x,
                z,
                queued,
            } => {
                let target = FixedVec3::new(Fixed::from_i32(*x), Fixed::ZERO, Fixed::from_i32(*z));
                let order = UnitOrder::point(*ability, target, *queued);
                self.match_state.issue_order(*player, units, order)?;
            }
            SessionOrder::DestroyUnit { unit } => {
                self.match_state.destroy_unit(*unit)?;
            }
            SessionOrder::SetTimeOfDay { tick_in_day } => {
                self.time_of_day.apply(
                    super::super::time_of_day::RuntimeEnvOrderKind::SetTimeOfDay {
                        tick_in_day: *tick_in_day,
                    },
                )?;
            }
            SessionOrder::StartTimer {
                one_shot,
                period_ticks,
            } => {
                let kind = if *one_shot {
                    super::super::hud::TimerKind::OneShot
                } else {
                    super::super::hud::TimerKind::Periodic
                };
                let now = self.hud.tick();
                self.hud.timers.start_timer(kind, *period_ticks, now)?;
            }
            SessionOrder::FireTrigger { trigger } => {
                self.match_state.fire_trigger(*trigger)?;
            }
            SessionOrder::Tick => {
                self.tick_all()?;
            }
        }
        Ok(())
    }

    /// One deterministic tick of every subsystem, in fixed order.
    fn tick_all(&mut self) -> Result<(), GameRuntimeError> {
        self.economy.tick()?;
        self.match_state.advance_tick()?;
        self.time_of_day.advance_tick()?;
        self.hud.run_ticks(1)?;
        self.applied_tick = self
            .applied_tick
            .checked_add(1)
            .ok_or(GameRuntimeError::Sim(crate::EngineError::SimTickOverflow))?;
        // #1851: the ECA trigger evaluator runs AFTER the subsystems advance (so it
        // observes this tick's timer expiries and unit deaths) and BEFORE the macro-AI
        // and fog recompute, a fixed position in the deterministic tick order.
        self.trigger_step()?;
        // #1786: the macro-AI acts as a deterministic order-source AFTER the subsystems
        // advance (so it observes fresh state) and BEFORE fog recompute (so its field
        // moves are reflected in vision this tick).
        self.ai_step()?;
        self.recompute_fog()?;
        Ok(())
    }

    fn move_field_unit(
        &mut self,
        field_id: u32,
        cell_x: i32,
        cell_z: i32,
    ) -> Result<(), GameRuntimeError> {
        let unit = self
            .field_units
            .iter_mut()
            .find(|u| u.id == field_id)
            .ok_or_else(|| GameRuntimeError::Invalid {
                field: "session.move_field_unit".to_string(),
                reason: format!("no field unit {field_id}"),
            })?;
        unit.cell_x = cell_x;
        unit.cell_z = cell_z;
        Ok(())
    }
}
