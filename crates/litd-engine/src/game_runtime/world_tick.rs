//! Per-tick system advance for [`super::EconomyWorld`] (#1785). Split out of `world.rs` to
//! hold the <500-line ratchet; this is a CHILD module of `world`, so it may touch the world's
//! private fields directly. Each function is one deterministic system: workers, builds, and
//! production. All movement/progress is integer-tick based -- no wall clock -- so replay is
//! exact.

use crate::{
    EngineError,
    math::{Fixed, FixedVec3},
    nav::NavCellCoord,
};

use super::super::economy::{apply_upkeep_multiplier, upkeep_tier_for};
use super::super::harvest::{WorkerEvent, WorkerPhase};
use super::super::structures::{RallyPoint, Structure};
use super::EconomyWorld;

impl EconomyWorld {
    pub(super) fn tick_workers(&mut self) -> Result<u32, EngineError> {
        let cells_per_sec = self.ruleset.worker_cells_per_sec;
        let tick_rate = self.ruleset.tick_rate;
        let deposit_ticks = self.ruleset.deposit_ticks;
        let mut deposits = 0_u32;
        let ids: Vec<u32> = self.workers.iter().map(|w| w.id).collect();
        for id in ids {
            let event = {
                let worker = self
                    .workers
                    .iter_mut()
                    .find(|w| w.id == id)
                    .expect("worker id");
                worker.tick(cells_per_sec, tick_rate, deposit_ticks)
            };
            match event {
                WorkerEvent::None => {}
                WorkerEvent::ArrivedAtNode => self.on_worker_at_node(id)?,
                WorkerEvent::ArrivedAtDepot => {}
                WorkerEvent::DepositComplete(amount) => {
                    self.on_worker_deposit(id, amount)?;
                    deposits += 1;
                }
            }
        }
        Ok(deposits)
    }

    fn on_worker_at_node(&mut self, worker_id: u32) -> Result<(), EngineError> {
        let (node_id, resource_key) = {
            let worker = self
                .workers
                .iter()
                .find(|w| w.id == worker_id)
                .expect("worker");
            (worker.node_id.clone(), worker.resource_key.clone())
        };
        let yield_per_trip = self
            .ruleset
            .nodes
            .iter()
            .find(|n| n.node_id == node_id)
            .map(|n| n.yield_per_trip)
            .unwrap_or(0);
        let remaining = self.node_remaining.get(&node_id).copied().unwrap_or(0);
        let taken = yield_per_trip.min(remaining);
        if taken == 0 {
            let worker = self
                .workers
                .iter_mut()
                .find(|w| w.id == worker_id)
                .expect("worker");
            worker.phase = WorkerPhase::Idle;
            return Ok(());
        }
        self.node_remaining.insert(node_id, remaining - taken);
        let path = self.path_cells(self.worker_cell(worker_id), self.depot)?;
        let worker = self
            .workers
            .iter_mut()
            .find(|w| w.id == worker_id)
            .expect("worker");
        worker.carried = taken;
        worker.resource_key = resource_key;
        worker.set_path(path, WorkerPhase::ToDepot);
        Ok(())
    }

    fn on_worker_deposit(&mut self, worker_id: u32, amount: u64) -> Result<(), EngineError> {
        let (resource_key, node_id) = {
            let worker = self
                .workers
                .iter()
                .find(|w| w.id == worker_id)
                .expect("worker");
            (worker.resource_key.clone(), worker.node_id.clone())
        };
        // Upkeep multiplier applies to income at deposit time (food-tier scaled, #837).
        let tier = upkeep_tier_for(&self.ruleset.upkeep_tiers, self.accounts.used_food());
        let credited = match tier {
            Some(tier) => apply_upkeep_multiplier(amount, tier),
            None => amount,
        };
        self.accounts.grant(&resource_key, credited)?;
        if self.node_remaining.get(&node_id).copied().unwrap_or(0) == 0 {
            let worker = self
                .workers
                .iter_mut()
                .find(|w| w.id == worker_id)
                .expect("worker");
            worker.phase = WorkerPhase::Idle;
            return Ok(());
        }
        let node_cell = self
            .ruleset
            .nodes
            .iter()
            .find(|n| n.node_id == node_id)
            .map(|n| NavCellCoord::new(n.cell_x, n.cell_z))
            .expect("node cell");
        let path = self.path_cells(self.depot, node_cell)?;
        let worker = self
            .workers
            .iter_mut()
            .find(|w| w.id == worker_id)
            .expect("worker");
        worker.set_path(path, WorkerPhase::ToNode);
        Ok(())
    }

    pub(super) fn tick_builds(&mut self) -> u32 {
        let mut completed = 0_u32;
        let mut supply_to_add = 0_u32;
        for structure in &mut self.structures {
            if structure.tick_build() {
                completed += 1;
                if !structure.supply_applied {
                    supply_to_add += structure.food_provided;
                    structure.supply_applied = true;
                }
            }
        }
        self.accounts.add_supply_cap(supply_to_add);
        completed
    }

    pub(super) fn tick_production(&mut self) -> Result<u32, EngineError> {
        let mut spawns: Vec<FixedVec3> = Vec::new();
        for structure in &mut self.structures {
            if !structure.complete {
                continue;
            }
            let Some(front) = structure.queue.front_mut() else {
                continue;
            };
            front.ticks_remaining = front.ticks_remaining.saturating_sub(1);
            if front.ticks_remaining == 0 {
                structure.queue.pop_front();
                let cell = rally_cell(structure);
                spawns.push(FixedVec3::new(
                    Fixed::from_i32(cell.0),
                    Fixed::ZERO,
                    Fixed::from_i32(cell.1),
                ));
            }
        }
        let mut trained = 0_u32;
        for position in spawns {
            self.sim
                .spawn_body(position, FixedVec3::ZERO, FixedVec3::ZERO)?;
            trained += 1;
        }
        Ok(trained)
    }

    fn worker_cell(&self, worker_id: u32) -> NavCellCoord {
        self.workers
            .iter()
            .find(|w| w.id == worker_id)
            .map(|w| w.cell)
            .unwrap_or(self.depot)
    }
}

fn rally_cell(structure: &Structure) -> (i32, i32) {
    match structure.rally {
        RallyPoint::Point { x, z } => (x, z),
        RallyPoint::Unit(_) => (structure.origin.x, structure.origin.z),
    }
}
