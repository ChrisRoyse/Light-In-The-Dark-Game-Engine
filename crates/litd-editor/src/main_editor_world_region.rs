use egui::RichText;
use litd_editor::{
    history::{EditorRegion, stable_fingerprint},
    world_creation::{parse_world_record, validate_world_record, write_world_record},
};
use litd_engine::{EngineError, math::Vec3};

use super::*;

#[derive(Debug, Clone)]
pub(super) struct WorldRegionDraft {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) center_x: f32,
    pub(super) center_y: f32,
    pub(super) center_z: f32,
    pub(super) half_x: f32,
    pub(super) half_y: f32,
    pub(super) half_z: f32,
}

impl Default for WorldRegionDraft {
    fn default() -> Self {
        Self {
            id: "region_1".to_string(),
            name: "New Region".to_string(),
            center_x: 8.0,
            center_y: 0.0,
            center_z: 8.0,
            half_x: 4.0,
            half_y: 2.0,
            half_z: 4.0,
        }
    }
}

impl EditorShellRuntime {
    pub(crate) fn apply_world_region_command(&mut self) -> Result<(), EngineError> {
        self.verify_created_world_command()?;
        let mut updated = self
            .world_creation
            .active_record
            .as_ref()
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.world.region.active_world".to_string(),
                reason: "world persistence verification produced no active record".to_string(),
            })?
            .clone();
        let draft = self.world_region.clone();
        updated.document.upsert_region(EditorRegion::new(
            draft.id.trim(),
            draft.name.trim(),
            Vec3::new(draft.center_x, draft.center_y, draft.center_z),
            Vec3::new(draft.half_x, draft.half_y, draft.half_z),
        ))?;
        updated.document.validate()?;
        updated.document_fingerprint = stable_fingerprint(&updated.document)?;
        updated.summary = format!(
            "{}; regions={}",
            updated.summary,
            updated.document.regions.len()
        );
        validate_world_record(&updated)?;
        let readback = write_world_record(&self.world_creation.aster_dir, &updated)?;
        let parsed = parse_world_record(&readback.bytes)?;
        if parsed.document_fingerprint != updated.document_fingerprint {
            return Err(EngineError::UiRenderInvalidConfig {
                field: "editor.world.region.readback".to_string(),
                reason: format!(
                    "region readback fingerprint drifted: expected={} actual={}",
                    updated.document_fingerprint, parsed.document_fingerprint
                ),
            });
        }
        self.world_creation.last_document_id = parsed.spec.calyx_document_id.clone();
        self.world_creation.last_summary = parsed.summary.clone();
        self.world_creation.last_terrain_cell_count = parsed.terrain_cell_count;
        self.world_creation.last_default_tile_count = parsed.default_tile_count;
        self.world_creation.last_aster_seq = readback.seq;
        self.world_creation.last_aster_graph_rows = readback.graph_rows;
        self.world_creation.active_record = Some(parsed);
        self.world_creation.status = format!(
            "region:{}:{}",
            draft.id.trim(),
            updated.document_fingerprint
        );
        self.world_creation.last_error.clear();
        Ok(())
    }

    pub(super) fn world_region_controls(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.label(RichText::new("Region rectangle").strong().color(GOLD));
        region_text_field(ui, "Id", &mut self.world_region.id);
        region_text_field(ui, "Name", &mut self.world_region.name);
        region_number_triplet(
            ui,
            "Center",
            &mut self.world_region.center_x,
            &mut self.world_region.center_y,
            &mut self.world_region.center_z,
        );
        region_number_triplet(
            ui,
            "Half size",
            &mut self.world_region.half_x,
            &mut self.world_region.half_y,
            &mut self.world_region.half_z,
        );
        if ui.button("Apply region").clicked()
            && let Err(error) = self.apply_world_region_command()
        {
            self.world_creation.record_error(&error);
            tracing::error!(error = %error, "region application failed");
        }
    }
}

fn region_text_field(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.horizontal(|ui| {
        ui.set_min_width(84.0);
        ui.label(RichText::new(label).color(TEXT_DIM));
        ui.text_edit_singleline(value);
    });
}

fn region_number_triplet(ui: &mut egui::Ui, label: &str, x: &mut f32, y: &mut f32, z: &mut f32) {
    ui.horizontal(|ui| {
        ui.set_min_width(84.0);
        ui.label(RichText::new(label).color(TEXT_DIM));
        ui.add(egui::DragValue::new(x).speed(0.25));
        ui.add(egui::DragValue::new(y).speed(0.25));
        ui.add(egui::DragValue::new(z).speed(0.25));
    });
}
