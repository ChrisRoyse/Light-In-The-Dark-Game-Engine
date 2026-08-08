use egui::RichText;
use litd_editor::history::stable_fingerprint;
use litd_editor::scenario::{
    DayNightCycle, MapDescription, MapOptions, MapRuleset, ScenarioDialogDraft, StartLocationPolicy,
};
use litd_editor::world_creation::{parse_world_record, write_world_record};
use litd_engine::EngineError;

use super::*;

#[derive(Debug, Clone)]
pub(super) struct WorldScenarioDraft {
    pub(super) suggested_players_min: u8,
    pub(super) suggested_players_max: u8,
    pub(super) allow_observers: bool,
    pub(super) hide_minimap_preview: bool,
    pub(super) mask_partial_vision: bool,
    pub(super) water_waves_cliff_shores: bool,
    pub(super) water_waves_rolling_shores: bool,
    pub(super) terrain_fog_enabled: bool,
    pub(super) day_night_cycle_enabled: bool,
}

impl Default for WorldScenarioDraft {
    fn default() -> Self {
        Self {
            suggested_players_min: 1,
            suggested_players_max: 4,
            allow_observers: true,
            hide_minimap_preview: false,
            mask_partial_vision: true,
            water_waves_cliff_shores: true,
            water_waves_rolling_shores: true,
            terrain_fog_enabled: true,
            day_night_cycle_enabled: true,
        }
    }
}

impl WorldScenarioDraft {
    pub(super) fn restore_from_options(&mut self, options: Option<&MapOptions>) {
        let options = options.cloned().unwrap_or_default();
        self.allow_observers = options.allow_observers;
        self.hide_minimap_preview = options.hide_minimap_preview;
        self.mask_partial_vision = options.mask_partial_vision;
        self.water_waves_cliff_shores = options.water_waves_cliff_shores;
        self.water_waves_rolling_shores = options.water_waves_rolling_shores;
        self.terrain_fog_enabled = options.terrain_fog_enabled;
        self.day_night_cycle_enabled = options.day_night_cycle == DayNightCycle::Enabled;
    }
}

impl EditorShellRuntime {
    pub(crate) fn save_world_scenario_command(&mut self) -> Result<(), EngineError> {
        let current = self.world_creation.active_record.as_ref().ok_or_else(|| {
            EngineError::UiRenderInvalidConfig {
                field: "editor.world.scenario.active_world".to_string(),
                reason: "create or load a world before saving scenario options".to_string(),
            }
        })?;
        let draft = &self.world_scenario;
        let world_info = ScenarioDialogDraft {
            metadata: MapDescription {
                name: current.spec.properties.display_name.clone(),
                suggested_players_min: draft.suggested_players_min,
                suggested_players_max: draft.suggested_players_max,
                author: "Light in the Dark editor".to_string(),
                description: current.spec.properties.description.clone(),
                recommended_players: format!(
                    "{}-{} players",
                    draft.suggested_players_min, draft.suggested_players_max
                ),
            },
            options: MapOptions {
                ruleset: MapRuleset::Custom,
                start_locations: StartLocationPolicy::Fixed,
                allow_observers: draft.allow_observers,
                hide_minimap_preview: draft.hide_minimap_preview,
                mask_partial_vision: draft.mask_partial_vision,
                fixed_player_settings: false,
                fixed_forces: false,
                water_waves_cliff_shores: draft.water_waves_cliff_shores,
                water_waves_rolling_shores: draft.water_waves_rolling_shores,
                terrain_fog_enabled: draft.terrain_fog_enabled,
                day_night_cycle: if draft.day_night_cycle_enabled {
                    DayNightCycle::Enabled
                } else {
                    DayNightCycle::Disabled
                },
            },
        }
        .apply()?;
        let mut record = current.clone();
        record.spec.properties.scenario_options = Some(world_info.options.clone());
        record.document.world_properties.scenario_options = Some(world_info.options.clone());
        record.document_fingerprint = stable_fingerprint(&record.document)?;
        let persisted = write_world_record(&self.world_creation.aster_dir, &record)?;
        let readback = parse_world_record(&persisted.bytes)?;
        if readback.document_fingerprint != record.document_fingerprint
            || readback.document.world_properties.scenario_options
                != Some(world_info.options.clone())
        {
            return Err(EngineError::UiRenderInvalidConfig {
                field: "editor.world.scenario.world_readback".to_string(),
                reason: "canonical world readback did not preserve scenario options".to_string(),
            });
        }
        let expected = world_info.stable_fingerprint()?;
        let actual = readback
            .document
            .world_properties
            .scenario_options
            .as_ref()
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.world.scenario.readback".to_string(),
                reason: "canonical world readback omitted scenario options".to_string(),
            })
            .and_then(|options| {
                ScenarioDialogDraft {
                    metadata: world_info.metadata.clone(),
                    options: options.clone(),
                }
                .apply()
            })?
            .stable_fingerprint()?;
        if expected != actual {
            return Err(EngineError::UiRenderInvalidConfig {
                field: "editor.world.scenario.readback".to_string(),
                reason: format!(
                    "scenario readback fingerprint drifted: expected={} actual={}",
                    expected, actual
                ),
            });
        }
        self.world_creation.active_record = Some(readback);
        self.world_creation.status = format!("scenario:{actual}");
        self.world_creation.last_error.clear();
        Ok(())
    }

    pub(super) fn world_scenario_controls(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.label(RichText::new("Scenario options").strong().color(GOLD));
        ui.horizontal(|ui| {
            ui.label(RichText::new("Players").color(TEXT_DIM));
            ui.add(
                egui::DragValue::new(&mut self.world_scenario.suggested_players_min).range(1..=24),
            );
            ui.add(
                egui::DragValue::new(&mut self.world_scenario.suggested_players_max).range(1..=24),
            );
        });
        ui.checkbox(&mut self.world_scenario.allow_observers, "Allow observers");
        ui.checkbox(
            &mut self.world_scenario.hide_minimap_preview,
            "Hide minimap preview",
        );
        ui.checkbox(
            &mut self.world_scenario.mask_partial_vision,
            "Mask partial vision",
        );
        ui.checkbox(
            &mut self.world_scenario.water_waves_cliff_shores,
            "Cliff-shore waves",
        );
        ui.checkbox(
            &mut self.world_scenario.water_waves_rolling_shores,
            "Rolling-shore waves",
        );
        ui.checkbox(&mut self.world_scenario.terrain_fog_enabled, "Terrain fog");
        ui.checkbox(
            &mut self.world_scenario.day_night_cycle_enabled,
            "Day/night cycle",
        );
        if ui.button("Save scenario options").clicked()
            && let Err(error) = self.save_world_scenario_command()
        {
            self.world_creation.record_error(&error);
            tracing::error!(error = %error, "scenario options save failed");
        }
    }
}
