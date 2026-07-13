//! #820 - hero system runtime: STR/AGI/INT attributes with derived stats, an XP
//! level curve, learnable hero abilities, and revival.
//!
//! Authored keys consumed:
//! - identity:   `object.display_name`, `object.rawcode`, `object.base_id`
//! - `hero.primary`            = str | agi | int
//! - `hero.strength|agility|intelligence` (>=0)  - level-1 base attributes
//! - `hero.str_per_level|agi_per_level|int_per_level` (>=0) - per-level growth
//! - `stats.hit_points|mana|armor` (>=0)         - level-1 base derived pools
//! - `hero.abilities`          = ref list of learnable hero-ability ids
//! - `hero.max_level` (>0, default 10)
//!
//! Derived-stat model (deterministic, integer only): max HP = base + STR*25,
//! max mana = base + INT*15, bonus armour = AGI/7, attack damage bonus = the
//! current value of the hero's primary attribute (WC3 primary-attribute rule).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::EngineError;

use super::{AuthoredProps, object_runtime_error};

pub const HP_PER_STRENGTH: i64 = 25;
pub const MANA_PER_INTELLIGENCE: i64 = 15;
pub const AGILITY_PER_ARMOR: i64 = 7;
pub const XP_STEP: u64 = 100;
pub const DEFAULT_MAX_LEVEL: u32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrimaryAttribute {
    Strength,
    Agility,
    Intelligence,
}

impl PrimaryAttribute {
    fn parse(raw: &str, object_id: &str) -> Result<Self, EngineError> {
        match raw {
            "str" | "strength" => Ok(Self::Strength),
            "agi" | "agility" => Ok(Self::Agility),
            "int" | "intelligence" => Ok(Self::Intelligence),
            other => Err(object_runtime_error(
                "hero.hero.primary",
                format!("object {object_id}: `{other}` is not a primary attribute [str,agi,int]"),
            )),
        }
    }
}

/// A hero lowered from authored editor data: base attributes, per-level growth,
/// base derived pools, and the set of learnable hero abilities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeroData {
    pub object_id: String,
    pub display_name: String,
    pub rawcode: String,
    pub base_id: Option<String>,
    pub primary: PrimaryAttribute,
    pub base_strength: i64,
    pub base_agility: i64,
    pub base_intelligence: i64,
    pub str_per_level: i64,
    pub agi_per_level: i64,
    pub int_per_level: i64,
    pub base_hit_points: i64,
    pub base_mana: i64,
    pub base_armor: i64,
    pub learnable_abilities: Vec<String>,
    pub max_level: u32,
}

impl HeroData {
    pub fn lower(object_id: &str, props: &BTreeMap<String, String>) -> Result<Self, EngineError> {
        let reader = AuthoredProps::new("hero", object_id, props);
        let max_level = reader.u32_or("hero.max_level", DEFAULT_MAX_LEVEL)?;
        if max_level == 0 {
            return Err(object_runtime_error(
                "hero.hero.max_level",
                format!("object {object_id}: max_level must be > 0"),
            ));
        }
        Ok(Self {
            object_id: object_id.to_string(),
            display_name: reader
                .opt_str("object.display_name")
                .unwrap_or(object_id)
                .to_string(),
            rawcode: reader.req_str("object.rawcode")?.to_string(),
            base_id: reader.opt_str("object.base_id").map(str::to_string),
            primary: PrimaryAttribute::parse(reader.req_str("hero.primary")?, object_id)?,
            base_strength: reader.req_nonneg_i64("hero.strength")?,
            base_agility: reader.req_nonneg_i64("hero.agility")?,
            base_intelligence: reader.req_nonneg_i64("hero.intelligence")?,
            str_per_level: reader.nonneg_i64_or("hero.str_per_level", 0)?,
            agi_per_level: reader.nonneg_i64_or("hero.agi_per_level", 0)?,
            int_per_level: reader.nonneg_i64_or("hero.int_per_level", 0)?,
            base_hit_points: reader.nonneg_i64_or("stats.hit_points", 0)?,
            base_mana: reader.nonneg_i64_or("stats.mana", 0)?,
            base_armor: reader.nonneg_i64_or("stats.armor", 0)?,
            learnable_abilities: reader.ref_list("hero.abilities"),
            max_level,
        })
    }

    /// Total accumulated XP required to *be* at `level` (level 1 = 0). Triangular:
    /// reaching level n from n-1 costs `XP_STEP * (n-1)`.
    pub fn xp_required_for_level(&self, level: u32) -> u64 {
        let n = u64::from(level.saturating_sub(1));
        XP_STEP * n * (n + 1) / 2
    }
}

/// Live hero state produced by the runtime; attributes grow as the hero levels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeroState {
    pub object_id: String,
    pub level: u32,
    pub xp: u64,
    pub strength: i64,
    pub agility: i64,
    pub intelligence: i64,
    pub ability_points: u32,
    pub learned_abilities: Vec<String>,
    pub current_hit_points: i64,
    pub current_mana: i64,
    pub alive: bool,
}

impl HeroState {
    /// Spawn a hero at level 1 with base attributes, full pools, and one ability
    /// point (the WC3 level-1 skill point).
    pub fn spawn(data: &HeroData) -> Self {
        let mut state = Self {
            object_id: data.object_id.clone(),
            level: 1,
            xp: 0,
            strength: data.base_strength,
            agility: data.base_agility,
            intelligence: data.base_intelligence,
            ability_points: 1,
            learned_abilities: Vec::new(),
            current_hit_points: 0,
            current_mana: 0,
            alive: true,
        };
        state.current_hit_points = state.max_hit_points(data);
        state.current_mana = state.max_mana(data);
        state
    }

    pub fn max_hit_points(&self, data: &HeroData) -> i64 {
        data.base_hit_points + self.strength * HP_PER_STRENGTH
    }

    pub fn max_mana(&self, data: &HeroData) -> i64 {
        data.base_mana + self.intelligence * MANA_PER_INTELLIGENCE
    }

    pub fn bonus_armor(&self, data: &HeroData) -> i64 {
        data.base_armor + self.agility / AGILITY_PER_ARMOR
    }

    /// Flat attack-damage bonus from the hero's primary attribute.
    pub fn attack_damage_bonus(&self, data: &HeroData) -> i64 {
        match data.primary {
            PrimaryAttribute::Strength => self.strength,
            PrimaryAttribute::Agility => self.agility,
            PrimaryAttribute::Intelligence => self.intelligence,
        }
    }

    fn derived(&self, data: &HeroData) -> HeroDerived {
        HeroDerived {
            max_hit_points: self.max_hit_points(data),
            max_mana: self.max_mana(data),
            bonus_armor: self.bonus_armor(data),
            attack_damage_bonus: self.attack_damage_bonus(data),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeroDerived {
    pub max_hit_points: i64,
    pub max_mana: i64,
    pub bonus_armor: i64,
    pub attack_damage_bonus: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelUpReadback {
    pub schema: String,
    pub object_id: String,
    pub xp_awarded: u64,
    pub levels_gained: u32,
    pub level: u32,
    pub xp: u64,
    pub strength: i64,
    pub agility: i64,
    pub intelligence: i64,
    pub ability_points: u32,
    pub derived: HeroDerived,
}

/// Award XP, crossing every level threshold it unlocks. Each level-up grows the
/// three attributes by their authored per-level rates, grants an ability point,
/// and tops the hero's pools up to their new maxima.
pub fn award_xp(data: &HeroData, state: &mut HeroState, amount: u64) -> LevelUpReadback {
    state.xp = state.xp.saturating_add(amount);
    let mut levels_gained = 0u32;
    while state.level < data.max_level && state.xp >= data.xp_required_for_level(state.level + 1) {
        state.level += 1;
        state.strength += data.str_per_level;
        state.agility += data.agi_per_level;
        state.intelligence += data.int_per_level;
        state.ability_points += 1;
        levels_gained += 1;
    }
    if levels_gained > 0 {
        state.current_hit_points = state.max_hit_points(data);
        state.current_mana = state.max_mana(data);
    }
    LevelUpReadback {
        schema: super::OBJECT_RUNTIME_SCHEMA.to_string(),
        object_id: state.object_id.clone(),
        xp_awarded: amount,
        levels_gained,
        level: state.level,
        xp: state.xp,
        strength: state.strength,
        agility: state.agility,
        intelligence: state.intelligence,
        ability_points: state.ability_points,
        derived: state.derived(data),
    }
}

/// Spend one ability point to learn a learnable hero ability. Fails loud if the
/// ability is not learnable, is already learned, or no ability point is available.
pub fn learn_ability(
    data: &HeroData,
    state: &mut HeroState,
    ability_id: &str,
) -> Result<(), EngineError> {
    if !data.learnable_abilities.iter().any(|id| id == ability_id) {
        return Err(object_runtime_error(
            "hero.hero.abilities",
            format!(
                "hero {}: `{ability_id}` is not a learnable ability",
                state.object_id
            ),
        ));
    }
    if state.learned_abilities.iter().any(|id| id == ability_id) {
        return Err(object_runtime_error(
            "hero.hero.abilities",
            format!(
                "hero {}: `{ability_id}` is already learned",
                state.object_id
            ),
        ));
    }
    if state.ability_points == 0 {
        return Err(object_runtime_error(
            "hero.hero.ability_points",
            format!(
                "hero {}: no ability point available to learn `{ability_id}`",
                state.object_id
            ),
        ));
    }
    state.ability_points -= 1;
    state.learned_abilities.push(ability_id.to_string());
    Ok(())
}

/// Apply lethal or non-lethal damage; a hero at <=0 HP is marked dead.
pub fn apply_damage(state: &mut HeroState, amount: i64) {
    state.current_hit_points -= amount;
    if state.current_hit_points <= 0 {
        state.current_hit_points = 0;
        state.alive = false;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviveReadback {
    pub schema: String,
    pub object_id: String,
    pub was_dead: bool,
    pub revived_hit_points: i64,
    pub revived_mana: i64,
    pub alive: bool,
}

/// Revive a hero, restoring full HP/mana at its current level's derived maxima.
pub fn revive(data: &HeroData, state: &mut HeroState) -> ReviveReadback {
    let was_dead = !state.alive;
    state.current_hit_points = state.max_hit_points(data);
    state.current_mana = state.max_mana(data);
    state.alive = true;
    ReviveReadback {
        schema: super::OBJECT_RUNTIME_SCHEMA.to_string(),
        object_id: state.object_id.clone(),
        was_dead,
        revived_hit_points: state.current_hit_points,
        revived_mana: state.current_mana,
        alive: state.alive,
    }
}

#[cfg(test)]
#[path = "object_runtime_hero_tests.rs"]
mod tests;
