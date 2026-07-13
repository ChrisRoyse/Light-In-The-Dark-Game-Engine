//! #819 - ability system runtime: passive / active / autocast abilities plus
//! base-ability templating.
//!
//! Authored keys consumed:
//! - identity: `object.display_name`, `object.rawcode`, `object.base_id`
//! - `ability.kind`      = passive | active | autocast | hero
//! - `ability.effect`    = damage | heal | armor_bonus | damage_bonus
//! - `ability.magnitude` (>0)          - effect strength
//! - `ability.mana_cost` (>=0)         - per-cast mana (active/autocast/hero)
//! - `ability.cooldown_ticks` (>=0)    - ticks between casts
//!
//! Base-ability templating mirrors the editor `copy_base_object`: a base template
//! bag plus an override bag lower into a derived ability. All cast arithmetic is
//! deterministic and RNG-free.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::EngineError;

use super::{AuthoredProps, object_runtime_error};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbilityKind {
    Passive,
    Active,
    Autocast,
    Hero,
}

impl AbilityKind {
    fn parse(raw: &str, object_id: &str) -> Result<Self, EngineError> {
        match raw {
            "passive" => Ok(Self::Passive),
            "active" => Ok(Self::Active),
            "autocast" => Ok(Self::Autocast),
            "hero" => Ok(Self::Hero),
            other => Err(object_runtime_error(
                "ability.ability.kind",
                format!(
                    "object {object_id}: `{other}` is not a valid ability kind [passive,active,autocast,hero]"
                ),
            )),
        }
    }

    /// Whether this ability is cast on command / automatically (as opposed to a
    /// permanently-applied passive).
    pub fn is_castable(self) -> bool {
        matches!(self, Self::Active | Self::Autocast | Self::Hero)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbilityEffect {
    Damage,
    Heal,
    ArmorBonus,
    DamageBonus,
}

impl AbilityEffect {
    fn parse(raw: &str, object_id: &str) -> Result<Self, EngineError> {
        match raw {
            "damage" => Ok(Self::Damage),
            "heal" => Ok(Self::Heal),
            "armor_bonus" => Ok(Self::ArmorBonus),
            "damage_bonus" => Ok(Self::DamageBonus),
            other => Err(object_runtime_error(
                "ability.ability.effect",
                format!(
                    "object {object_id}: `{other}` is not a valid effect [damage,heal,armor_bonus,damage_bonus]"
                ),
            )),
        }
    }
}

/// An ability lowered from authored editor data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbilityData {
    pub object_id: String,
    pub display_name: String,
    pub rawcode: String,
    pub base_id: Option<String>,
    pub kind: AbilityKind,
    pub effect: AbilityEffect,
    pub magnitude: i64,
    pub mana_cost: i64,
    pub cooldown_ticks: u32,
}

/// Merge an authored base-ability template with an override bag (override wins),
/// exactly as the editor `copy_base_object` composes a derived object.
pub fn template_ability(
    base: &BTreeMap<String, String>,
    overrides: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut merged = base.clone();
    for (key, value) in overrides {
        merged.insert(key.clone(), value.clone());
    }
    merged
}

impl AbilityData {
    pub fn lower(object_id: &str, props: &BTreeMap<String, String>) -> Result<Self, EngineError> {
        let reader = AuthoredProps::new("ability", object_id, props);
        let kind = AbilityKind::parse(reader.req_str("ability.kind")?, object_id)?;
        let effect = AbilityEffect::parse(reader.req_str("ability.effect")?, object_id)?;
        Ok(Self {
            object_id: object_id.to_string(),
            display_name: reader
                .opt_str("object.display_name")
                .unwrap_or(object_id)
                .to_string(),
            rawcode: reader.req_str("object.rawcode")?.to_string(),
            base_id: reader.opt_str("object.base_id").map(str::to_string),
            kind,
            effect,
            magnitude: reader.req_positive_i64("ability.magnitude")?,
            mana_cost: reader.nonneg_i64_or("ability.mana_cost", 0)?,
            cooldown_ticks: reader.u32_or("ability.cooldown_ticks", 0)?,
        })
    }

    /// Apply a passive ability's permanent modifier to a holder's armour and
    /// flat damage bonus. Non-stat passives (or any castable ability) are inert
    /// here and return the holder unchanged.
    pub fn apply_passive(&self, armor: i64, damage_bonus: i64) -> (i64, i64) {
        match (self.kind, self.effect) {
            (AbilityKind::Passive, AbilityEffect::ArmorBonus) => {
                (armor + self.magnitude, damage_bonus)
            }
            (AbilityKind::Passive, AbilityEffect::DamageBonus) => {
                (armor, damage_bonus + self.magnitude)
            }
            _ => (armor, damage_bonus),
        }
    }
}

/// Mutable caster resources consumed by castable abilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CasterState {
    pub mana: i64,
    pub cooldown_remaining: u32,
}

impl CasterState {
    pub fn new(mana: i64) -> Self {
        Self {
            mana,
            cooldown_remaining: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CastRejection {
    NotCastable,
    OnCooldown,
    InsufficientMana,
}

/// One resolved cast against a target (HP delta already applied by the caller
/// through the returned `target_hp_after`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastReadback {
    pub schema: String,
    pub ability: String,
    pub tick: u32,
    pub mana_before: i64,
    pub mana_after: i64,
    pub target_hp_before: i64,
    pub target_hp_after: i64,
    pub effect_applied: i64,
    pub rejected: Option<CastRejection>,
}

/// Attempt to cast a castable ability at `tick`. On success the caster's mana is
/// charged and its cooldown set; the target HP is adjusted for damage/heal
/// effects. On failure the state is untouched and a [`CastRejection`] is recorded.
pub fn cast(
    ability: &AbilityData,
    caster: &mut CasterState,
    target_hp: i64,
    tick: u32,
) -> CastReadback {
    let mana_before = caster.mana;
    let mut readback = CastReadback {
        schema: super::OBJECT_RUNTIME_SCHEMA.to_string(),
        ability: ability.object_id.clone(),
        tick,
        mana_before,
        mana_after: mana_before,
        target_hp_before: target_hp,
        target_hp_after: target_hp,
        effect_applied: 0,
        rejected: None,
    };
    if !ability.kind.is_castable() {
        readback.rejected = Some(CastRejection::NotCastable);
        return readback;
    }
    if caster.cooldown_remaining > 0 {
        readback.rejected = Some(CastRejection::OnCooldown);
        return readback;
    }
    if caster.mana < ability.mana_cost {
        readback.rejected = Some(CastRejection::InsufficientMana);
        return readback;
    }
    caster.mana -= ability.mana_cost;
    caster.cooldown_remaining = ability.cooldown_ticks;
    let (hp_after, applied) = match ability.effect {
        AbilityEffect::Damage => (target_hp - ability.magnitude, ability.magnitude),
        AbilityEffect::Heal => (target_hp + ability.magnitude, ability.magnitude),
        AbilityEffect::ArmorBonus | AbilityEffect::DamageBonus => (target_hp, 0),
    };
    readback.mana_after = caster.mana;
    readback.target_hp_after = hp_after;
    readback.effect_applied = applied;
    readback
}

/// Full-state readback of an autocast run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutocastReadback {
    pub schema: String,
    pub ability: String,
    pub ticks: u32,
    pub casts_landed: u32,
    pub mana_final: i64,
    pub target_hp_final: i64,
    pub casts: Vec<CastReadback>,
}

/// Simulate an autocast ability firing whenever it is off-cooldown and the caster
/// can afford it. Cooldown ticks down each tick; a fired cast resets it.
pub fn simulate_autocast(
    ability: &AbilityData,
    caster: &mut CasterState,
    mut target_hp: i64,
    ticks: u32,
) -> AutocastReadback {
    let mut casts = Vec::new();
    let mut landed = 0u32;
    for tick in 1..=ticks {
        if caster.cooldown_remaining > 0 {
            caster.cooldown_remaining -= 1;
        }
        if caster.cooldown_remaining == 0 && caster.mana >= ability.mana_cost {
            let readback = cast(ability, caster, target_hp, tick);
            if readback.rejected.is_none() {
                target_hp = readback.target_hp_after;
                landed += 1;
                casts.push(readback);
            }
        }
    }
    AutocastReadback {
        schema: super::OBJECT_RUNTIME_SCHEMA.to_string(),
        ability: ability.object_id.clone(),
        ticks,
        casts_landed: landed,
        mana_final: caster.mana,
        target_hp_final: target_hp,
        casts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn firebolt_props() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("object.display_name".to_string(), "Firebolt".to_string()),
            ("object.rawcode".to_string(), "AHfb".to_string()),
            ("ability.kind".to_string(), "active".to_string()),
            ("ability.effect".to_string(), "damage".to_string()),
            ("ability.magnitude".to_string(), "80".to_string()),
            ("ability.mana_cost".to_string(), "35".to_string()),
            ("ability.cooldown_ticks".to_string(), "3".to_string()),
        ])
    }

    #[test]
    fn lowers_active_ability() {
        let ability = AbilityData::lower("ability.firebolt", &firebolt_props()).unwrap();
        assert_eq!(ability.kind, AbilityKind::Active);
        assert_eq!(ability.effect, AbilityEffect::Damage);
        assert_eq!(ability.magnitude, 80);
        assert_eq!(ability.mana_cost, 35);
        assert_eq!(ability.cooldown_ticks, 3);
    }

    #[test]
    fn passive_armor_bonus_applies_to_holder() {
        let props = BTreeMap::from([
            ("object.rawcode".to_string(), "Adef".to_string()),
            ("ability.kind".to_string(), "passive".to_string()),
            ("ability.effect".to_string(), "armor_bonus".to_string()),
            ("ability.magnitude".to_string(), "5".to_string()),
        ]);
        let ability = AbilityData::lower("ability.defend", &props).unwrap();
        assert_eq!(ability.apply_passive(2, 0), (7, 0));
    }

    #[test]
    fn cast_charges_mana_and_sets_cooldown() {
        let ability = AbilityData::lower("ability.firebolt", &firebolt_props()).unwrap();
        let mut caster = CasterState::new(100);
        let readback = cast(&ability, &mut caster, 300, 1);
        assert_eq!(readback.rejected, None);
        assert_eq!(readback.target_hp_after, 220);
        assert_eq!(caster.mana, 65);
        assert_eq!(caster.cooldown_remaining, 3);
    }

    #[test]
    fn cast_rejects_when_out_of_mana() {
        let ability = AbilityData::lower("ability.firebolt", &firebolt_props()).unwrap();
        let mut caster = CasterState::new(10);
        let readback = cast(&ability, &mut caster, 300, 1);
        assert_eq!(readback.rejected, Some(CastRejection::InsufficientMana));
        assert_eq!(caster.mana, 10);
    }

    #[test]
    fn autocast_is_gated_by_mana_and_cooldown() {
        let mut props = firebolt_props();
        props.insert("ability.kind".to_string(), "autocast".to_string());
        let ability = AbilityData::lower("ability.firebolt", &props).unwrap();
        let mut caster = CasterState::new(100); // 100 mana / 35 = 2 casts affordable
        let readback = simulate_autocast(&ability, &mut caster, 500, 20);
        assert_eq!(readback.casts_landed, 2);
        assert_eq!(readback.mana_final, 30);
        assert_eq!(readback.target_hp_final, 340); // 500 - 2*80
    }

    #[test]
    fn base_template_plus_override_lowers_derived_ability() {
        let base = firebolt_props();
        let overrides = BTreeMap::from([
            ("ability.magnitude".to_string(), "140".to_string()),
            ("object.base_id".to_string(), "ability.firebolt".to_string()),
        ]);
        let merged = template_ability(&base, &overrides);
        let derived = AbilityData::lower("ability.firebolt_greater", &merged).unwrap();
        assert_eq!(derived.magnitude, 140);
        assert_eq!(derived.mana_cost, 35); // inherited from base
        assert_eq!(derived.base_id.as_deref(), Some("ability.firebolt"));
    }

    #[test]
    fn invalid_kind_is_rejected() {
        let mut props = firebolt_props();
        props.insert("ability.kind".to_string(), "toggle".to_string());
        assert!(AbilityData::lower("ability.bad", &props).is_err());
    }
}
