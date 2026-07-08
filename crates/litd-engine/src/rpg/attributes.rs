use std::collections::{BTreeMap, BTreeSet};

use litd_hash::sha256_hex;
use serde::Serialize;

use crate::EngineError;

use super::attributes_types::*;

pub fn derive_character_stats(
    input: &AttributeBuildInput,
    table: &DerivedStatFormulaTable,
) -> Result<AttributeDerivedReadback, EngineError> {
    validate_table(table)?;
    let caps = validate_input(input)?;
    let mut attribute_mods = AttributeScores::ZERO;
    let mut derived_mods = DerivedStats::ZERO;
    let mut resistance_mods: BTreeMap<String, i32> = BTreeMap::new();
    let allowed = resistance_allowlist();
    for modifier in &input.modifiers {
        attribute_mods =
            checked_add_scores(attribute_mods, modifier.attributes, "attributes.modifier")?;
        checked_add_derived(&mut derived_mods, &modifier.derived, "derived.modifier")?;
        validate_modifier_resistances(modifier, &allowed)?;
        for resistance in &modifier.resistances {
            let entry = resistance_mods
                .entry(resistance.resistance_id.clone())
                .or_default();
            *entry = add_i32(
                *entry,
                resistance.amount,
                "resistance.modifier",
                resistance.resistance_id.as_str(),
            )?;
        }
    }
    let uncapped = checked_add_scores(input.base, attribute_mods, "attributes.effective")?;
    let (effective, cap_clamps) = apply_caps(uncapped, caps);
    let derived = DerivedStats {
        hit_points: eval_formula(
            &table.hit_points,
            input.level,
            effective,
            derived_mods.hit_points,
        )?,
        mana: eval_formula(&table.mana, input.level, effective, derived_mods.mana)?,
        movement: eval_formula(
            &table.movement,
            input.level,
            effective,
            derived_mods.movement,
        )?,
        hitroll: eval_formula(&table.hitroll, input.level, effective, derived_mods.hitroll)?,
        damroll: eval_formula(&table.damroll, input.level, effective, derived_mods.damroll)?,
        armor_class: eval_formula(
            &table.armor_class,
            input.level,
            effective,
            derived_mods.armor_class,
        )?,
        carry_weight: eval_formula(
            &table.carry_weight,
            input.level,
            effective,
            derived_mods.carry_weight,
        )?,
        wield_weight: eval_formula(
            &table.wield_weight,
            input.level,
            effective,
            derived_mods.wield_weight,
        )?,
    };
    let mut resistances = Vec::with_capacity(table.resistances.len());
    for formula in &table.resistances {
        let modifier = resistance_mods
            .get(&formula.resistance_id)
            .copied()
            .unwrap_or_default();
        resistances.push(ResistanceReadback {
            resistance_id: formula.resistance_id.clone(),
            value: eval_resistance(formula, effective, modifier)?,
        });
    }
    let gear_modifier_count = input
        .modifiers
        .iter()
        .filter(|modifier| modifier.source == StatModifierSource::Gear)
        .count();
    let input_sha256 = serialize_sha256(input)?;
    let table_sha256 = serialize_sha256(table)?;
    let mut readback = AttributeDerivedReadback {
        schema: RPG_STATS_SCHEMA.to_string(),
        character_id: input.character_id.clone(),
        race_id: input.race_id.clone(),
        level: input.level,
        base_attributes: input.base,
        race_caps: caps,
        uncapped_attributes: uncapped,
        effective_attributes: effective,
        cap_clamps,
        derived,
        resistances,
        modifier_count: input.modifiers.len(),
        gear_modifier_count,
        affect_modifier_count: input.modifiers.len() - gear_modifier_count,
        input_sha256,
        table_sha256,
        result_sha256: String::new(),
    };
    readback.result_sha256 = serialize_sha256(&result_fingerprint_payload(&readback))?;
    Ok(readback)
}

fn validate_table(table: &DerivedStatFormulaTable) -> Result<(), EngineError> {
    if table.schema != RPG_STATS_SCHEMA {
        return invalid("table.schema", format!("expected {RPG_STATS_SCHEMA}"));
    }
    for (field, formula) in [
        ("hit_points", &table.hit_points),
        ("mana", &table.mana),
        ("movement", &table.movement),
        ("hitroll", &table.hitroll),
        ("damroll", &table.damroll),
        ("armor_class", &table.armor_class),
        ("carry_weight", &table.carry_weight),
        ("wield_weight", &table.wield_weight),
    ] {
        validate_formula(field, formula)?;
    }
    if table.resistances.len() != DEFAULT_RESISTANCE_IDS.len() {
        return invalid(
            "table.resistances",
            "must cover every default resistance id once",
        );
    }
    let allowed = resistance_allowlist();
    let mut seen = BTreeSet::new();
    for resistance in &table.resistances {
        validate_token("table.resistance_id", &resistance.resistance_id)?;
        if !allowed.contains(resistance.resistance_id.as_str()) {
            return invalid(
                "table.resistance_id",
                format!("unknown resistance {}", resistance.resistance_id),
            );
        }
        if !seen.insert(resistance.resistance_id.as_str()) {
            return invalid(
                "table.resistance_id",
                format!("duplicate resistance {}", resistance.resistance_id),
            );
        }
        validate_formula(&resistance.resistance_id, &resistance.as_formula())?;
    }
    Ok(())
}

fn validate_input(input: &AttributeBuildInput) -> Result<AttributeScores, EngineError> {
    validate_token("character_id", &input.character_id)?;
    validate_token("race_id", &input.race_id)?;
    if input.level == 0 || input.level > 100 {
        return invalid("level", "must be inside 1..=100");
    }
    validate_positive_scores("attributes.base", input.base)?;
    let caps = read_race_caps(input)?;
    for (name, base_value) in input.base.pairs() {
        let cap = score_field(caps, name);
        if base_value > cap {
            return invalid(
                format!("attributes.base.{name}"),
                format!("base {base_value} exceeds race cap {cap}"),
            );
        }
    }
    if input.modifiers.len() > 64 {
        return invalid("modifiers", "at most 64 gear/affect modifiers are allowed");
    }
    let mut modifier_ids = BTreeSet::new();
    for modifier in &input.modifiers {
        validate_token("modifier_id", &modifier.modifier_id)?;
        if !modifier_ids.insert(modifier.modifier_id.as_str()) {
            return invalid(
                "modifier_id",
                format!("duplicate modifier {}", modifier.modifier_id),
            );
        }
        validate_modifier_scores("modifiers.attributes", modifier.attributes)?;
    }
    Ok(caps)
}

fn read_race_caps(input: &AttributeBuildInput) -> Result<AttributeScores, EngineError> {
    if input.race_caps.is_empty() {
        return invalid("race_caps", "at least one race cap row is required");
    }
    let mut races = BTreeMap::new();
    for race in &input.race_caps {
        validate_token("race_caps.race_id", &race.race_id)?;
        validate_positive_scores("race_caps.caps", race.caps)?;
        if races.insert(race.race_id.as_str(), race.caps).is_some() {
            return invalid("race_caps.race_id", format!("duplicate {}", race.race_id));
        }
    }
    races
        .get(input.race_id.as_str())
        .copied()
        .ok_or_else(|| EngineError::RpgStatsInvalidConfig {
            field: "race_id".to_string(),
            reason: format!("missing race cap row for {}", input.race_id),
        })
}

fn validate_formula(field: &str, formula: &StatFormula) -> Result<(), EngineError> {
    if formula.min > formula.max {
        return invalid(field, "min must be <= max");
    }
    if !(-100_000..=100_000).contains(&formula.base)
        || !(-100_000..=100_000).contains(&formula.per_level)
    {
        return invalid(field, "base and per_level must be inside -100000..=100000");
    }
    for (name, value) in formula.coefficients.pairs() {
        if !(-100..=100).contains(&value) {
            return invalid(
                format!("{field}.{name}"),
                "coefficient must be inside -100..=100",
            );
        }
    }
    Ok(())
}

fn validate_modifier_resistances(
    modifier: &StatModifier,
    allowed: &BTreeSet<&'static str>,
) -> Result<(), EngineError> {
    if modifier.resistances.len() > DEFAULT_RESISTANCE_IDS.len() {
        return invalid("modifiers.resistances", "too many resistance modifiers");
    }
    let mut seen = BTreeSet::new();
    for resistance in &modifier.resistances {
        validate_token("modifiers.resistance_id", &resistance.resistance_id)?;
        if !allowed.contains(resistance.resistance_id.as_str()) {
            return invalid(
                "modifiers.resistance_id",
                format!("unknown resistance {}", resistance.resistance_id),
            );
        }
        if !seen.insert(resistance.resistance_id.as_str()) {
            return invalid(
                "modifiers.resistance_id",
                format!(
                    "duplicate resistance {} in modifier",
                    resistance.resistance_id
                ),
            );
        }
        if !(-500..=500).contains(&resistance.amount) {
            return invalid("modifiers.resistance.amount", "must be inside -500..=500");
        }
    }
    Ok(())
}

fn checked_add_scores(
    lhs: AttributeScores,
    rhs: AttributeScores,
    field: &str,
) -> Result<AttributeScores, EngineError> {
    Ok(AttributeScores {
        strength: add_i16(lhs.strength, rhs.strength, field, "strength")?,
        intelligence: add_i16(lhs.intelligence, rhs.intelligence, field, "intelligence")?,
        wisdom: add_i16(lhs.wisdom, rhs.wisdom, field, "wisdom")?,
        dexterity: add_i16(lhs.dexterity, rhs.dexterity, field, "dexterity")?,
        constitution: add_i16(lhs.constitution, rhs.constitution, field, "constitution")?,
        charisma: add_i16(lhs.charisma, rhs.charisma, field, "charisma")?,
    })
}

fn checked_add_derived(
    lhs: &mut DerivedStats,
    rhs: &DerivedStats,
    field: &str,
) -> Result<(), EngineError> {
    lhs.hit_points = add_i32(lhs.hit_points, rhs.hit_points, field, "hit_points")?;
    lhs.mana = add_i32(lhs.mana, rhs.mana, field, "mana")?;
    lhs.movement = add_i32(lhs.movement, rhs.movement, field, "movement")?;
    lhs.hitroll = add_i32(lhs.hitroll, rhs.hitroll, field, "hitroll")?;
    lhs.damroll = add_i32(lhs.damroll, rhs.damroll, field, "damroll")?;
    lhs.armor_class = add_i32(lhs.armor_class, rhs.armor_class, field, "armor_class")?;
    lhs.carry_weight = add_i32(lhs.carry_weight, rhs.carry_weight, field, "carry_weight")?;
    lhs.wield_weight = add_i32(lhs.wield_weight, rhs.wield_weight, field, "wield_weight")?;
    Ok(())
}

fn validate_positive_scores(field: &str, scores: AttributeScores) -> Result<(), EngineError> {
    for (name, value) in scores.pairs() {
        if !(1..=100).contains(&value) {
            return invalid(format!("{field}.{name}"), "must be inside 1..=100");
        }
    }
    Ok(())
}

fn validate_modifier_scores(field: &str, scores: AttributeScores) -> Result<(), EngineError> {
    for (name, value) in scores.pairs() {
        if !(-100..=100).contains(&value) {
            return invalid(format!("{field}.{name}"), "must be inside -100..=100");
        }
    }
    Ok(())
}

fn apply_caps(
    uncapped: AttributeScores,
    caps: AttributeScores,
) -> (AttributeScores, Vec<AttributeCapClamp>) {
    let mut clamps = Vec::new();
    let effective = AttributeScores {
        strength: cap_score("strength", uncapped.strength, caps.strength, &mut clamps),
        intelligence: cap_score(
            "intelligence",
            uncapped.intelligence,
            caps.intelligence,
            &mut clamps,
        ),
        wisdom: cap_score("wisdom", uncapped.wisdom, caps.wisdom, &mut clamps),
        dexterity: cap_score("dexterity", uncapped.dexterity, caps.dexterity, &mut clamps),
        constitution: cap_score(
            "constitution",
            uncapped.constitution,
            caps.constitution,
            &mut clamps,
        ),
        charisma: cap_score("charisma", uncapped.charisma, caps.charisma, &mut clamps),
    };
    (effective, clamps)
}

fn cap_score(name: &str, value: i16, cap: i16, clamps: &mut Vec<AttributeCapClamp>) -> i16 {
    let capped = value.clamp(1, cap);
    if capped != value {
        clamps.push(AttributeCapClamp {
            attribute: name.to_string(),
            uncapped: value,
            capped,
            cap,
        });
    }
    capped
}

fn eval_formula(
    formula: &StatFormula,
    level: u16,
    effective: AttributeScores,
    modifier: i32,
) -> Result<i32, EngineError> {
    let value = formula
        .base
        .checked_add(i32::from(level) * formula.per_level)
        .and_then(|value| value.checked_add(effective.dot(formula.coefficients)))
        .and_then(|value| value.checked_add(modifier))
        .ok_or_else(|| EngineError::RpgStatsInvalidConfig {
            field: "formula.value".to_string(),
            reason: "derived stat overflowed i32".to_string(),
        })?;
    Ok(value.clamp(formula.min, formula.max))
}

fn eval_resistance(
    formula: &ResistanceFormula,
    effective: AttributeScores,
    modifier: i32,
) -> Result<i32, EngineError> {
    let value = formula
        .base
        .checked_add(effective.dot(formula.coefficients))
        .and_then(|value| value.checked_add(modifier))
        .ok_or_else(|| EngineError::RpgStatsInvalidConfig {
            field: "resistance.value".to_string(),
            reason: "resistance stat overflowed i32".to_string(),
        })?;
    Ok(value.clamp(formula.min, formula.max))
}

fn score_field(scores: AttributeScores, name: &str) -> i16 {
    match name {
        "strength" => scores.strength,
        "intelligence" => scores.intelligence,
        "wisdom" => scores.wisdom,
        "dexterity" => scores.dexterity,
        "constitution" => scores.constitution,
        "charisma" => scores.charisma,
        _ => unreachable!("fixed attribute field"),
    }
}

fn add_i16(lhs: i16, rhs: i16, field: &str, name: &str) -> Result<i16, EngineError> {
    lhs.checked_add(rhs)
        .ok_or_else(|| EngineError::RpgStatsInvalidConfig {
            field: format!("{field}.{name}"),
            reason: "attribute value overflowed i16".to_string(),
        })
}

fn add_i32(lhs: i32, rhs: i32, field: &str, name: &str) -> Result<i32, EngineError> {
    lhs.checked_add(rhs)
        .ok_or_else(|| EngineError::RpgStatsInvalidConfig {
            field: format!("{field}.{name}"),
            reason: "derived modifier overflowed i32".to_string(),
        })
}

fn resistance_allowlist() -> BTreeSet<&'static str> {
    DEFAULT_RESISTANCE_IDS.into_iter().collect()
}

fn validate_token(field: &str, value: &str) -> Result<(), EngineError> {
    if value.is_empty() {
        return invalid(field, "must be non-empty");
    }
    if value.len() > 96 {
        return invalid(field, "must be 96 bytes or shorter");
    }
    if !value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-' || byte == b'.')
    {
        return invalid(
            field,
            "must use ASCII letters, digits, dot, underscore, or dash",
        );
    }
    Ok(())
}

fn invalid<T>(field: impl Into<String>, reason: impl std::fmt::Display) -> Result<T, EngineError> {
    Err(EngineError::RpgStatsInvalidConfig {
        field: field.into(),
        reason: reason.to_string(),
    })
}

fn serialize_sha256<T: Serialize>(value: &T) -> Result<String, EngineError> {
    serde_json::to_vec(value)
        .map(|bytes| sha256_hex(&bytes))
        .map_err(|error| EngineError::SerializationFailed {
            format: "json",
            reason: format!("serialize RPG stats readback: {error}"),
        })
}

fn result_fingerprint_payload(readback: &AttributeDerivedReadback) -> serde_json::Value {
    serde_json::json!({
        "schema": readback.schema,
        "character_id": readback.character_id,
        "race_id": readback.race_id,
        "level": readback.level,
        "effective_attributes": readback.effective_attributes,
        "derived": readback.derived,
        "resistances": readback.resistances,
        "input_sha256": readback.input_sha256,
        "table_sha256": readback.table_sha256,
    })
}

trait ResistanceFormulaExt {
    fn as_formula(&self) -> StatFormula;
}

impl ResistanceFormulaExt for ResistanceFormula {
    fn as_formula(&self) -> StatFormula {
        StatFormula {
            base: self.base,
            per_level: 0,
            coefficients: self.coefficients,
            min: self.min,
            max: self.max,
        }
    }
}
