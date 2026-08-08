use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::game_package_support::{game_package_error, invalid_game_package};
use crate::EngineError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeScenarioOptions {
    pub ruleset: RuntimeScenarioRuleset,
    pub start_locations: RuntimeStartLocationPolicy,
    pub allow_observers: bool,
    pub hide_minimap_preview: bool,
    pub mask_partial_vision: bool,
    pub fixed_player_settings: bool,
    pub fixed_forces: bool,
    pub water_waves_cliff_shores: bool,
    pub water_waves_rolling_shores: bool,
    pub terrain_fog_enabled: bool,
    pub day_night_cycle: RuntimeDayNightCycle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuntimeScenarioRuleset {
    Melee,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuntimeStartLocationPolicy {
    Fixed,
    Random,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuntimeDayNightCycle {
    Enabled,
    Disabled,
}

impl RuntimeScenarioOptions {
    fn validate(&self) -> Result<(), EngineError> {
        if self.ruleset == RuntimeScenarioRuleset::Melee {
            if self.start_locations != RuntimeStartLocationPolicy::Random {
                return invalid_game_package(
                    "document.world_properties.scenario_options.start_locations",
                    "melee maps require random start locations",
                );
            }
            if self.fixed_forces || self.fixed_player_settings {
                return invalid_game_package(
                    "document.world_properties.scenario_options.fixed_forces",
                    "melee maps cannot lock custom forces or player settings",
                );
            }
        }
        if self.fixed_player_settings && !self.fixed_forces {
            return invalid_game_package(
                "document.world_properties.scenario_options.fixed_player_settings",
                "fixed player settings require fixed custom forces",
            );
        }
        Ok(())
    }
}

pub(super) fn parse_from_lowered_document(
    document: &Value,
) -> Result<Option<RuntimeScenarioOptions>, EngineError> {
    let Some(properties) = document.get("world_properties") else {
        return Ok(None);
    };
    let Some(properties) = properties.as_object() else {
        return invalid_game_package(
            "document.world_properties",
            "world_properties must be an object",
        );
    };
    let Some(raw) = properties.get("scenario_options") else {
        return invalid_game_package(
            "document.world_properties.scenario_options",
            "lowered runtime document must carry canonical scenario options",
        );
    };
    let options =
        serde_json::from_value::<RuntimeScenarioOptions>(raw.clone()).map_err(|error| {
            game_package_error(
                "document.world_properties.scenario_options",
                format!("parse canonical scenario options: {error}"),
            )
        })?;
    options.validate()?;
    Ok(Some(options))
}

#[cfg(all(test, feature = "full-tests"))]
mod tests {
    use super::*;

    #[test]
    fn unknown_runtime_option_fails_closed_at_package_boundary() {
        let mut options = serde_json::json!({
            "ruleset": "Custom",
            "start_locations": "Fixed",
            "allow_observers": true,
            "hide_minimap_preview": false,
            "mask_partial_vision": true,
            "fixed_player_settings": false,
            "fixed_forces": false,
            "water_waves_cliff_shores": true,
            "water_waves_rolling_shores": true,
            "terrain_fog_enabled": true,
            "day_night_cycle": "Enabled"
        });
        options["future_runtime_option"] = serde_json::json!(true);
        let document = serde_json::json!({
            "world_properties": {"scenario_options": options}
        });

        let error = parse_from_lowered_document(&document).unwrap_err();
        assert_eq!(error.code(), "LITD-GAME-PACKAGE-INVALID-CONFIG");
        assert!(error.to_string().contains("future_runtime_option"));
    }
}
