//! #818 - unit data editor runtime: lower an authored unit property bag into a
//! typed [`UnitData`] and simulate its in-game combat + movement behaviour.
//!
//! Authored keys consumed (as written by the editor `mcp_object_tools`):
//! - identity: `object.display_name`, `object.rawcode`, `object.base_id`, `object.category`
//! - stats:    `stats.hit_points` (>0), `stats.mana` (>=0), `stats.armor` (>=0)
//! - combat:   `combat.damage` ("min-max" or single), `combat.attack_cooldown_ticks` (>0)
//! - movement: `movement.speed` (units/tick, >=0)
//! - art:      `art.model`, `sound.ready` (opaque presentation strings)
//! - techtree: `techtree.requires` (ref list)
//!
//! Combat mitigation is deterministic integer arithmetic (no RNG): the average
//! of the authored damage range minus the defender armour, floored at 1. This
//! keeps every duel outcome reproducible and Full-State-Verifiable.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::EngineError;

use super::AuthoredProps;

pub const MIN_MITIGATED_DAMAGE: i64 = 1;

/// A unit lowered from authored editor data, ready for the runtime sim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitData {
    pub object_id: String,
    pub display_name: String,
    pub rawcode: String,
    pub base_id: Option<String>,
    pub hit_points: i64,
    pub mana: i64,
    pub armor: i64,
    pub damage_min: i64,
    pub damage_max: i64,
    pub attack_cooldown_ticks: u32,
    pub move_speed: i64,
    pub model: Option<String>,
    pub ready_sound: Option<String>,
    pub tech_requirements: Vec<String>,
}

impl UnitData {
    /// Lower an authored unit property bag (fails loud on any malformed field).
    pub fn lower(object_id: &str, props: &BTreeMap<String, String>) -> Result<Self, EngineError> {
        let reader = AuthoredProps::new("unit", object_id, props);
        let (damage_min, damage_max) = reader.damage_range("combat.damage")?;
        Ok(Self {
            object_id: object_id.to_string(),
            display_name: reader
                .opt_str("object.display_name")
                .unwrap_or(object_id)
                .to_string(),
            rawcode: reader.req_str("object.rawcode")?.to_string(),
            base_id: reader.opt_str("object.base_id").map(str::to_string),
            hit_points: reader.req_positive_i64("stats.hit_points")?,
            mana: reader.nonneg_i64_or("stats.mana", 0)?,
            armor: reader.nonneg_i64_or("stats.armor", 0)?,
            damage_min,
            damage_max,
            attack_cooldown_ticks: {
                let ticks = reader.req_u32("combat.attack_cooldown_ticks")?;
                if ticks == 0 {
                    return Err(super::object_runtime_error(
                        "unit.combat.attack_cooldown_ticks",
                        format!("object {object_id}: attack_cooldown_ticks must be > 0"),
                    ));
                }
                ticks
            },
            move_speed: reader.nonneg_i64_or("movement.speed", 0)?,
            model: reader.opt_str("art.model").map(str::to_string),
            ready_sound: reader.opt_str("sound.ready").map(str::to_string),
            tech_requirements: reader.ref_list("techtree.requires"),
        })
    }

    /// Deterministic per-hit damage this unit deals to a defender: the average of
    /// the authored damage range, mitigated by the defender's flat armour, never
    /// below [`MIN_MITIGATED_DAMAGE`].
    pub fn damage_against(&self, defender_armor: i64) -> i64 {
        let average = (self.damage_min + self.damage_max) / 2;
        (average - defender_armor).max(MIN_MITIGATED_DAMAGE)
    }
}

/// Full-state readback of a two-unit melee duel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitDuelReadback {
    pub schema: String,
    pub left: String,
    pub right: String,
    pub left_hits_for: i64,
    pub right_hits_for: i64,
    pub ticks_elapsed: u32,
    pub left_hp_final: i64,
    pub right_hp_final: i64,
    pub left_attacks_landed: u32,
    pub right_attacks_landed: u32,
    pub outcome: DuelOutcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuelOutcome {
    LeftWins,
    RightWins,
    Draw,
    Timeout,
}

/// Simulate a deterministic melee duel: both units start in range and auto-attack
/// on their own cooldown. Within a tick the `left` unit's due blow resolves first.
/// Runs until one unit's HP reaches 0 or `max_ticks` elapse.
pub fn simulate_duel(left: &UnitData, right: &UnitData, max_ticks: u32) -> UnitDuelReadback {
    let left_hit = left.damage_against(right.armor);
    let right_hit = right.damage_against(left.armor);
    let mut left_hp = left.hit_points;
    let mut right_hp = right.hit_points;
    let mut left_attacks = 0u32;
    let mut right_attacks = 0u32;
    let mut elapsed = 0u32;
    let mut outcome = DuelOutcome::Timeout;

    for tick in 1..=max_ticks {
        elapsed = tick;
        if tick % left.attack_cooldown_ticks == 0 && left_hp > 0 {
            right_hp -= left_hit;
            left_attacks += 1;
        }
        if right_hp <= 0 {
            outcome = if left_hp > 0 {
                DuelOutcome::LeftWins
            } else {
                DuelOutcome::Draw
            };
            break;
        }
        if tick % right.attack_cooldown_ticks == 0 && right_hp > 0 {
            left_hp -= right_hit;
            right_attacks += 1;
        }
        if left_hp <= 0 {
            outcome = if right_hp > 0 {
                DuelOutcome::RightWins
            } else {
                DuelOutcome::Draw
            };
            break;
        }
    }

    UnitDuelReadback {
        schema: super::OBJECT_RUNTIME_SCHEMA.to_string(),
        left: left.object_id.clone(),
        right: right.object_id.clone(),
        left_hits_for: left_hit,
        right_hits_for: right_hit,
        ticks_elapsed: elapsed,
        left_hp_final: left_hp,
        right_hp_final: right_hp,
        left_attacks_landed: left_attacks,
        right_attacks_landed: right_attacks,
        outcome,
    }
}

/// Full-state readback of a unit advancing across the field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitAdvanceReadback {
    pub schema: String,
    pub unit: String,
    pub move_speed: i64,
    pub distance: i64,
    pub ticks: u32,
    pub position: i64,
    pub arrived_at_tick: Option<u32>,
}

/// Simulate a unit advancing from position 0 toward `distance`, moving
/// `move_speed` units each tick and clamping at the destination.
pub fn simulate_advance(unit: &UnitData, distance: i64, ticks: u32) -> UnitAdvanceReadback {
    let mut position = 0i64;
    let mut arrived_at_tick = None;
    for tick in 1..=ticks {
        if position < distance {
            position = (position + unit.move_speed).min(distance);
        }
        if arrived_at_tick.is_none() && position >= distance {
            arrived_at_tick = Some(tick);
        }
    }
    UnitAdvanceReadback {
        schema: super::OBJECT_RUNTIME_SCHEMA.to_string(),
        unit: unit.object_id.clone(),
        move_speed: unit.move_speed,
        distance,
        ticks,
        position,
        arrived_at_tick,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn footman_props() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("object.display_name".to_string(), "Footman".to_string()),
            ("object.rawcode".to_string(), "hfoo".to_string()),
            ("stats.hit_points".to_string(), "420".to_string()),
            ("stats.armor".to_string(), "2".to_string()),
            ("combat.damage".to_string(), "12-14".to_string()),
            ("combat.attack_cooldown_ticks".to_string(), "2".to_string()),
            ("movement.speed".to_string(), "27".to_string()),
            (
                "art.model".to_string(),
                "units/human/Footman/Footman.mdl".to_string(),
            ),
            ("techtree.requires".to_string(), "hbar|none".to_string()),
        ])
    }

    fn grunt_props() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("object.display_name".to_string(), "Grunt".to_string()),
            ("object.rawcode".to_string(), "ogru".to_string()),
            ("stats.hit_points".to_string(), "700".to_string()),
            ("stats.armor".to_string(), "1".to_string()),
            ("combat.damage".to_string(), "19-25".to_string()),
            ("combat.attack_cooldown_ticks".to_string(), "3".to_string()),
            ("movement.speed".to_string(), "30".to_string()),
        ])
    }

    #[test]
    fn lowers_all_authored_unit_fields() {
        let unit = UnitData::lower("unit.footman", &footman_props()).unwrap();
        assert_eq!(unit.hit_points, 420);
        assert_eq!(unit.armor, 2);
        assert_eq!((unit.damage_min, unit.damage_max), (12, 14));
        assert_eq!(unit.attack_cooldown_ticks, 2);
        assert_eq!(unit.move_speed, 27);
        assert_eq!(unit.rawcode, "hfoo");
        assert_eq!(unit.tech_requirements, vec!["hbar".to_string()]);
        assert!(unit.model.is_some());
    }

    #[test]
    fn duel_outcome_follows_authored_stats() {
        let footman = UnitData::lower("unit.footman", &footman_props()).unwrap();
        let grunt = UnitData::lower("unit.grunt", &grunt_props()).unwrap();
        // footman avg dmg 13 - grunt armor 1 = 12 per hit every 2 ticks.
        // grunt avg dmg 22 - footman armor 2 = 20 per hit every 3 ticks.
        assert_eq!(footman.damage_against(grunt.armor), 12);
        assert_eq!(grunt.damage_against(footman.armor), 20);
        let readback = simulate_duel(&footman, &grunt, 1_000);
        assert_eq!(readback.outcome, DuelOutcome::RightWins);
        assert!(readback.left_hp_final <= 0);
        assert!(readback.right_hp_final > 0);
    }

    #[test]
    fn advance_clamps_at_destination() {
        let grunt = UnitData::lower("unit.grunt", &grunt_props()).unwrap();
        let readback = simulate_advance(&grunt, 100, 10);
        assert_eq!(readback.position, 100);
        assert_eq!(readback.arrived_at_tick, Some(4)); // 30,60,90,100
    }

    #[test]
    fn zero_cooldown_is_rejected() {
        let mut props = footman_props();
        props.insert("combat.attack_cooldown_ticks".to_string(), "0".to_string());
        assert!(UnitData::lower("unit.bad", &props).is_err());
    }

    #[test]
    fn non_positive_hit_points_is_rejected() {
        let mut props = footman_props();
        props.insert("stats.hit_points".to_string(), "0".to_string());
        assert!(UnitData::lower("unit.bad", &props).is_err());
    }

    #[test]
    fn malformed_damage_range_is_rejected() {
        let mut props = footman_props();
        props.insert("combat.damage".to_string(), "20-10".to_string());
        assert!(UnitData::lower("unit.bad", &props).is_err());
    }
}
