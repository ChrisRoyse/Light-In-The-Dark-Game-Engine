//! #1786 macro-AI order-source: [`AiDirector`] emits typed [`super::SessionOrder`]s each
//! tick from fog-visible state only (no omniscient cheat). Cursors fold into the session
//! hash. #1860 strikes use [`super::SessionOrder::ApplyDamage`] (multi-hit HP), not
//! instant `DestroyUnit`. M1: single economy per slot; blueprint-derived enemy knowledge
//! still gated by `fog.is_visible` before any strike.

use litd_hash::Fnv1a64;

use super::super::ai_profile::{AI_HANDICAP_UNITY_PERMILLE, AiWaveTargetKind, LoweredAiProfile};
use super::super::datasets::LoweredRuntimeConstants;
use super::super::groups::OrderTargetKind;
use super::super::lowered::LoweredEconomyRuleset;
use super::GameRuntimeError;
use super::{MatchRuntimeSession, SessionOrder};

/// One key AI decision, retained for the FSV/log tick timeline. Deterministic (a pure
/// function of the hashed cursors), so it is not itself hashed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiTimelineEvent {
    pub tick: u64,
    pub player: u8,
    pub kind: &'static str,
    pub detail: String,
}

/// All authored macro-AI opponents composed into one deterministic order-source.
#[derive(Debug, Default, Clone)]
pub struct AiDirector {
    executors: Vec<AiExecutor>,
    timeline: Vec<AiTimelineEvent>,
}

impl AiDirector {
    /// Build the director from the lowered profiles + the verified blueprint units +
    /// economy costs. Ordered by controlled player for a stable iteration/hash.
    pub(super) fn new(
        profiles: &[LoweredAiProfile],
        blueprint_units: &[(u32, u8, bool)], // (unit, owner, is_structure)
        economy: &LoweredEconomyRuleset,
        constants: &LoweredRuntimeConstants,
    ) -> Result<Self, GameRuntimeError> {
        let mut executors = Vec::with_capacity(profiles.len());
        for profile in profiles {
            executors.push(AiExecutor::new(
                profile.clone(),
                blueprint_units,
                economy,
                constants,
            )?);
        }
        executors.sort_by_key(|e| e.profile.controlled_player);
        Ok(Self {
            executors,
            timeline: Vec::new(),
        })
    }

    pub fn timeline(&self) -> &[AiTimelineEvent] {
        &self.timeline
    }

    pub fn is_active(&self) -> bool {
        !self.executors.is_empty()
    }

    /// Fold every executor's mutable cursors into the session hash. Removing this call is
    /// the "AI state stops being hashed" mutation the determinism test falsifies.
    pub(super) fn fold_hash(&self, hasher: &mut Fnv1a64) {
        hasher.update_u64_le(self.executors.len() as u64);
        for exec in &self.executors {
            exec.fold_hash(hasher);
        }
    }
}

/// The per-profile runtime executor: immutable authored plan + derived caches + the mutable
/// cursors that are the AI's live state.
#[derive(Debug, Clone)]
struct AiExecutor {
    profile: LoweredAiProfile,
    own_fields: Vec<u32>,
    enemy_structs: Vec<u32>,
    home_cell: (i32, i32),
    enemy_cell: (i32, i32),
    army_gold: u64,
    army_lumber: u64,
    army_food: u32,
    build_costs: Vec<(u64, u64)>,
    build_trains_army: Vec<bool>,
    // Mutable cursors (the hashed AI state):
    build_cursor: usize,
    workers_spawned: u32,
    army_trained: u32,
    army_structure_instance: Option<u32>,
    next_predicted_instance: u32,
    wave_sent: bool,
    strikes_done: u32,
    retreating: bool,
    resume_tick: u64,
    retreat_count: u32,
    retreat_latch: bool,
    supply_block_noted: bool,
}

impl AiExecutor {
    fn new(
        profile: LoweredAiProfile,
        blueprint_units: &[(u32, u8, bool)],
        economy: &LoweredEconomyRuleset,
        constants: &LoweredRuntimeConstants,
    ) -> Result<Self, GameRuntimeError> {
        let cp = profile.controlled_player;
        let own_fields: Vec<u32> = blueprint_units
            .iter()
            .filter(|(_, owner, is_struct)| *owner == cp && !*is_struct)
            .map(|(unit, _, _)| *unit)
            .collect();
        let enemy_structs: Vec<u32> = blueprint_units
            .iter()
            .filter(|(_, owner, is_struct)| *owner != cp && *is_struct)
            .map(|(unit, _, _)| *unit)
            .collect();
        let enemy_owner = blueprint_units
            .iter()
            .filter(|(_, owner, _)| *owner != cp)
            .map(|(_, owner, _)| *owner)
            .min()
            .unwrap_or(cp);
        let army =
            economy
                .unit(&profile.army_unit_id)
                .ok_or_else(|| GameRuntimeError::Invalid {
                    field: "ai.army_unit".to_string(),
                    reason: format!("army unit {} absent from economy", profile.army_unit_id),
                })?;
        let mut build_costs = Vec::with_capacity(profile.build_order.len());
        let mut build_trains_army = Vec::with_capacity(profile.build_order.len());
        for step in &profile.build_order {
            let def =
                economy
                    .structure(&step.struct_id)
                    .ok_or_else(|| GameRuntimeError::Invalid {
                        field: "ai.build_step".to_string(),
                        reason: format!("structure {} absent from economy", step.struct_id),
                    })?;
            build_costs.push((u64::from(def.gold_cost), u64::from(def.lumber_cost)));
            build_trains_army.push(def.trains.iter().any(|t| t == &profile.army_unit_id));
        }
        Ok(Self {
            own_fields,
            enemy_structs,
            home_cell: super::start_cell(cp, constants),
            enemy_cell: super::start_cell(enemy_owner, constants),
            army_gold: u64::from(army.gold_cost),
            army_lumber: u64::from(army.lumber_cost),
            army_food: army.food_cost,
            build_costs,
            build_trains_army,
            profile,
            build_cursor: 0,
            workers_spawned: 0,
            army_trained: 0,
            army_structure_instance: None,
            next_predicted_instance: 0,
            wave_sent: false,
            strikes_done: 0,
            retreating: false,
            resume_tick: 0,
            retreat_count: 0,
            retreat_latch: false,
            supply_block_noted: false,
        })
    }

    fn fold_hash(&self, hasher: &mut Fnv1a64) {
        hasher.update_u8(self.profile.controlled_player);
        hasher.update_u64_le(self.build_cursor as u64);
        hasher.update_u64_le(u64::from(self.workers_spawned));
        hasher.update_u64_le(u64::from(self.army_trained));
        hasher.update_u64_le(self.army_structure_instance.map_or(u64::MAX, u64::from));
        hasher.update_u64_le(u64::from(self.next_predicted_instance));
        hasher.update_u8(u8::from(self.wave_sent));
        hasher.update_u64_le(u64::from(self.strikes_done));
        hasher.update_u8(u8::from(self.retreating));
        hasher.update_u64_le(self.resume_tick);
        hasher.update_u64_le(u64::from(self.retreat_count));
        hasher.update_u8(u8::from(self.retreat_latch));
        hasher.update_u8(u8::from(self.supply_block_noted));
    }

    fn worker_id(&self) -> u32 {
        1_000_000 + u32::from(self.profile.controlled_player) * 1000 + self.workers_spawned
    }
}

impl AiDirector {
    /// Test-only mutation of a live AI cursor, used by the mutation-falsifiable determinism
    /// test: bumping it MUST change `combined_state_hash`. If the AI fold is severed from the
    /// hash, the bump becomes invisible and that test fails -- which is the point.
    #[cfg(test)]
    pub(crate) fn debug_bump_cursor(&mut self) -> bool {
        match self.executors.first_mut() {
            Some(exec) => {
                exec.build_cursor = exec.build_cursor.wrapping_add(1);
                true
            }
            None => false,
        }
    }
}

impl MatchRuntimeSession {
    /// One deterministic macro-AI step, called from `tick_all` after the subsystems have
    /// advanced. Reads live state, emits typed orders, dispatches them internally (they are
    /// NOT logged -- the executor is regenerated on replay). Fail-loud on any rejected order.
    pub(super) fn ai_step(&mut self) -> Result<(), GameRuntimeError> {
        if !self.ai.is_active() {
            return Ok(());
        }
        let mut director = std::mem::take(&mut self.ai);
        let mut plan: Vec<SessionOrder> = Vec::new();
        // Plan each executor from an immutable view of self, recording timeline events.
        let tick = self.applied_tick;
        for exec in &mut director.executors {
            self.plan_executor(exec, tick, &mut director.timeline, &mut plan)?;
        }
        for order in plan {
            self.dispatch(&order)?;
        }
        self.ai = director;
        Ok(())
    }

    fn plan_executor(
        &self,
        exec: &mut AiExecutor,
        tick: u64,
        timeline: &mut Vec<AiTimelineEvent>,
        plan: &mut Vec<SessionOrder>,
    ) -> Result<(), GameRuntimeError> {
        if !tick.is_multiple_of(u64::from(exec.profile.decision_interval_ticks)) {
            return Ok(());
        }
        let cp = exec.profile.controlled_player;
        let mut note = |kind: &'static str, detail: String| {
            timeline.push(AiTimelineEvent {
                tick,
                player: cp,
                kind,
                detail,
            });
        };

        // --- Retreat state machine: react to losing economy (own structures). ---
        if exec.retreating && tick >= exec.resume_tick {
            exec.retreating = false;
            exec.wave_sent = false; // re-form + re-send the assault after regrouping
            note(
                "RESUME",
                format!("regroup complete; resuming assault at tick {tick}"),
            );
        }
        if exec.profile.retreat_when_structures_below > 0 && !exec.retreating && !exec.retreat_latch
        {
            let own = self.match_state.structure_count(cp)?;
            if own < exec.profile.retreat_when_structures_below {
                exec.retreating = true;
                exec.retreat_latch = true;
                exec.retreat_count += 1;
                exec.resume_tick = tick + u64::from(exec.profile.retreat_cooldown_ticks);
                for field in &exec.own_fields {
                    plan.push(SessionOrder::MoveFieldUnit {
                        field_id: *field,
                        cell_x: exec.home_cell.0,
                        cell_z: exec.home_cell.1,
                    });
                }
                note(
                    "RETREAT",
                    format!(
                        "structures {own} < {}; pulling back to base, resume at {}",
                        exec.profile.retreat_when_structures_below, exec.resume_tick
                    ),
                );
                return Ok(()); // skip other actions this tick
            }
        }

        // --- Authorized resource handicap (flat per-decision trickle; 1000 = none). ---
        if exec.profile.handicap_permille > AI_HANDICAP_UNITY_PERMILLE {
            let bonus = u64::from(exec.profile.handicap_permille - AI_HANDICAP_UNITY_PERMILLE);
            plan.push(SessionOrder::GrantResource {
                key: "gold".to_string(),
                amount: bonus,
            });
        }

        if exec.retreating {
            return Ok(());
        }

        // --- Economy: grow workers to target. ---
        if exec.workers_spawned < exec.profile.worker_target {
            let worker_id = exec.worker_id();
            plan.push(SessionOrder::AddWorker {
                worker_id,
                node_id: exec.profile.worker_node_id.clone(),
            });
            exec.workers_spawned += 1;
            note("WORKER", format!("harvester {worker_id} to node"));
        }

        // --- Build order: place next structure when gold-gated + affordable. ---
        if exec.build_cursor < exec.profile.build_order.len() {
            let step = &exec.profile.build_order[exec.build_cursor];
            let (gold_cost, lumber_cost) = exec.build_costs[exec.build_cursor];
            let accounts = self.economy.accounts();
            if accounts.balance("gold") >= step.at_gold
                && accounts.can_afford("gold", gold_cost)
                && accounts.can_afford("lumber", lumber_cost)
            {
                plan.push(SessionOrder::PlaceStructure {
                    struct_id: step.struct_id.clone(),
                    x: step.cell_x,
                    z: step.cell_z,
                });
                if exec.build_trains_army[exec.build_cursor]
                    && exec.army_structure_instance.is_none()
                {
                    exec.army_structure_instance = Some(exec.next_predicted_instance);
                }
                note(
                    "BUILD",
                    format!(
                        "place {} (instance {})",
                        step.struct_id, exec.next_predicted_instance
                    ),
                );
                exec.next_predicted_instance += 1;
                exec.build_cursor += 1;
            }
        }

        // --- Train the army, supply-gated (blocked handled, not spinning). ---
        if exec.army_trained < exec.profile.wave_size
            && let Some(instance) = exec.army_structure_instance
            && self.economy.structure(instance).is_some_and(|s| s.complete)
        {
            let accounts = self.economy.accounts();
            if accounts.would_exceed_supply(exec.army_food) {
                if !exec.supply_block_noted {
                    exec.supply_block_noted = true;
                    note(
                        "SUPPLY_BLOCKED",
                        format!(
                            "training {} blocked at supply cap {}",
                            exec.profile.army_unit_id,
                            accounts.supply_cap()
                        ),
                    );
                }
            } else if accounts.can_afford("gold", exec.army_gold)
                && accounts.can_afford("lumber", exec.army_lumber)
            {
                plan.push(SessionOrder::TrainUnit {
                    instance_id: instance,
                    unit_id: exec.profile.army_unit_id.clone(),
                });
                exec.army_trained += 1;
                exec.supply_block_noted = false;
                note(
                    "TRAIN",
                    format!("army {} #{}", exec.profile.army_unit_id, exec.army_trained),
                );
            }
        }

        // --- Wave: once the army bodies are actually MASSED (produced, not merely queued),
        // commit the field group toward the enemy base. ---
        if exec.army_trained >= exec.profile.wave_size
            && self.economy.unit_body_count() as u64 >= u64::from(exec.profile.wave_size)
            && !exec.wave_sent
            && !exec.own_fields.is_empty()
        {
            self.emit_wave(exec, plan);
            exec.wave_sent = true;
            note(
                "WAVE_SENT",
                format!(
                    "{} massed; {} field units advance to {:?}",
                    exec.profile.wave_size,
                    exec.own_fields.len(),
                    exec.enemy_cell
                ),
            );
        }

        // #1860: fog-gated ApplyDamage strike (multi-hit; not instant DestroyUnit).
        if exec.wave_sent {
            match exec.profile.wave_target_kind {
                AiWaveTargetKind::VisibleEnemyStructure => {
                    if self
                        .fog
                        .is_visible(u32::from(cp), exec.enemy_cell.0, exec.enemy_cell.1)
                    {
                        let damage = self.constants.strike_damage_milli;
                        for target in &exec.enemy_structs {
                            if self.match_state.is_alive(*target)? {
                                let hp_before = self.match_state.hp_milli(*target)?;
                                plan.push(SessionOrder::ApplyDamage {
                                    target: *target,
                                    amount_milli: damage,
                                });
                                exec.strikes_done += 1;
                                let will_kill = damage >= hp_before;
                                note(
                                    "STRIKE",
                                    format!(
                                        "wave damages visible enemy structure {target} for {damage} milli (hp {hp_before}->{}); kill={}",
                                        hp_before.saturating_sub(damage),
                                        will_kill
                                    ),
                                );
                                break; // one strike per decision tick
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Emit the group/select/move orders that form + send the wave, plus the fog-emitting
    /// field moves that carry the units to the enemy base.
    fn emit_wave(&self, exec: &AiExecutor, plan: &mut Vec<SessionOrder>) {
        let cp = exec.profile.controlled_player;
        for field in &exec.own_fields {
            plan.push(SessionOrder::AddToGroup {
                player: cp,
                unit: *field,
            });
        }
        plan.push(SessionOrder::SelectUnits {
            player: cp,
            units: exec.own_fields.clone(),
        });
        // Issue a real point-target move through the group when the units carry a Point
        // ability (editor-lowered mobile units do); otherwise fog-move alone advances them.
        if let Some(ability) = self.first_point_ability(&exec.own_fields) {
            plan.push(SessionOrder::IssueMove {
                player: cp,
                units: exec.own_fields.clone(),
                ability,
                x: exec.enemy_cell.0,
                z: exec.enemy_cell.1,
                queued: false,
            });
        }
        for field in &exec.own_fields {
            plan.push(SessionOrder::MoveFieldUnit {
                field_id: *field,
                cell_x: exec.enemy_cell.0,
                cell_z: exec.enemy_cell.1,
            });
        }
    }

    /// The first Point-target ability shared-authored on the wave units, if any.
    fn first_point_ability(&self, units: &[u32]) -> Option<u16> {
        let unit = *units.first()?;
        let caps = self.match_state.capabilities(unit).ok()?;
        caps.iter()
            .find(|c| c.target_kind == OrderTargetKind::Point)
            .map(|c| c.ability)
    }
}

#[cfg(test)]
#[path = "session_ai_tests.rs"]
mod session_ai_tests;
