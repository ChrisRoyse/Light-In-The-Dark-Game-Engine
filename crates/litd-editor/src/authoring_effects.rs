//! Validation for versioned, deterministic authored-ability behavior.

use std::collections::BTreeSet;

use litd_engine::EngineError;

use super::{
    AbilityProjectileBehavior, LoweredAbilityBehavior, LoweredAbilityEffect, invalid_authoring,
};

const MAX_DAMAGE_TYPE_BYTES: usize = 96;

pub(super) fn validate_lowered_ability_behavior(
    behavior: &LoweredAbilityBehavior,
) -> Result<(), EngineError> {
    if let AbilityProjectileBehavior::Homing {
        speed_milli_units_per_tick,
        turn_milli_degrees_per_tick,
    } = behavior.projectile
    {
        if speed_milli_units_per_tick == 0 {
            return invalid_authoring(
                "toml.behavior.projectile.speed_milli_units_per_tick",
                "homing projectile speed must be non-zero",
            );
        }
        if turn_milli_degrees_per_tick == 0 {
            return invalid_authoring(
                "toml.behavior.projectile.turn_milli_degrees_per_tick",
                "homing projectile turn rate must be non-zero",
            );
        }
    }
    if behavior.effects.is_empty() {
        return invalid_authoring(
            "toml.behavior.effects",
            "version 2 ability behavior requires at least one typed effect",
        );
    }
    let mut kinds = BTreeSet::new();
    for effect in &behavior.effects {
        let kind = effect_kind(effect);
        if !kinds.insert(kind) {
            return invalid_authoring(
                "toml.behavior.effects",
                format!("duplicate {kind} effect"),
            );
        }
        match effect {
            LoweredAbilityEffect::Damage {
                amount,
                damage_type,
            } => {
                if *amount == 0 {
                    return invalid_authoring(
                        "toml.behavior.effects.damage.amount",
                        "damage amount must be non-zero",
                    );
                }
                validate_damage_type(damage_type)?;
            }
            LoweredAbilityEffect::Slow {
                speed_multiplier_milli,
                duration_ticks,
            } => {
                if !(1..=999).contains(speed_multiplier_milli) {
                    return invalid_authoring(
                        "toml.behavior.effects.slow.speed_multiplier_milli",
                        "slow multiplier must be between 1 and 999 milli",
                    );
                }
                if *duration_ticks == 0 {
                    return invalid_authoring(
                        "toml.behavior.effects.slow.duration_ticks",
                        "slow duration must be non-zero",
                    );
                }
            }
        }
    }
    Ok(())
}

fn effect_kind(effect: &LoweredAbilityEffect) -> &'static str {
    match effect {
        LoweredAbilityEffect::Damage { .. } => "damage",
        LoweredAbilityEffect::Slow { .. } => "slow",
    }
}

fn validate_damage_type(damage_type: &str) -> Result<(), EngineError> {
    if damage_type.trim().is_empty()
        || damage_type.len() > MAX_DAMAGE_TYPE_BYTES
        || damage_type.contains(['\n', '\r', '\t'])
    {
        return invalid_authoring(
            "toml.behavior.effects.damage.damage_type",
            format!(
                "damage type must be non-empty single-line text at most {MAX_DAMAGE_TYPE_BYTES} bytes"
            ),
        );
    }
    Ok(())
}
