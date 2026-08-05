use litd_editor::{
    history::{EditorTerrainStamp, stable_fingerprint},
    world_creation::{parse_world_record, validate_world_record, write_world_record},
};
use litd_engine::{
    EngineError,
    math::{Transform, Vec3},
};

use super::*;

#[derive(Debug, Clone)]
pub(super) struct WorldTerrainStampDraft {
    pub(super) id: String,
    pub(super) kind: String,
    pub(super) origin_x: i32,
    pub(super) origin_z: i32,
    pub(super) width_tiles: u32,
    pub(super) height_tiles: u32,
    pub(super) height_delta: f32,
}

impl Default for WorldTerrainStampDraft {
    fn default() -> Self {
        Self {
            id: "terrain_stamp_1".to_string(),
            kind: "raise".to_string(),
            origin_x: 2,
            origin_z: 2,
            width_tiles: 4,
            height_tiles: 3,
            height_delta: 1.0,
        }
    }
}

impl EditorShellRuntime {
    pub(crate) fn apply_world_terrain_stamp_command(&mut self) -> Result<(), EngineError> {
        self.verify_created_world_command()?;
        let mut updated = self
            .world_creation
            .active_record
            .as_ref()
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.world.terrain.active_world".to_string(),
                reason: "persistence verification produced no active world".to_string(),
            })?
            .clone();
        let draft = &self.world_terrain_stamp;
        let stamp = EditorTerrainStamp::new(
            draft.id.trim(),
            draft.kind.trim(),
            Transform::from_translation(Vec3::new(
                draft.origin_x as f32,
                0.0,
                draft.origin_z as f32,
            )),
            draft.width_tiles,
            draft.height_tiles,
            draft.height_delta,
        );
        updated.document.upsert_terrain_stamp(stamp)?;
        updated.document.validate()?;
        updated.document_fingerprint = stable_fingerprint(&updated.document)?;
        updated.summary = format!(
            "{}; terrain_stamps={}",
            updated.summary,
            updated.document.terrain_stamps.len(),
        );
        validate_world_record(&updated)?;

        let readback = write_world_record(&self.world_creation.aster_dir, &updated)?;
        let parsed = parse_world_record(&readback.bytes)?;
        if parsed.document_fingerprint != updated.document_fingerprint {
            return Err(EngineError::UiRenderInvalidConfig {
                field: "editor.world.terrain.readback".to_string(),
                reason: format!(
                    "terrain stamp readback fingerprint drifted: expected={} actual={}",
                    updated.document_fingerprint, parsed.document_fingerprint,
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
            "terrain:{}:{}",
            draft.id.trim(),
            updated.document_fingerprint,
        );
        self.world_creation.last_error.clear();
        Ok(())
    }

    pub(super) fn world_terrain_controls(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.label(egui::RichText::new("Terrain stamp").strong().color(GOLD));
        terrain_text_field(ui, "Id", &mut self.world_terrain_stamp.id);
        terrain_text_field(ui, "Kind", &mut self.world_terrain_stamp.kind);
        terrain_number_pair(
            ui,
            "Origin",
            &mut self.world_terrain_stamp.origin_x,
            &mut self.world_terrain_stamp.origin_z,
        );
        terrain_number_pair_u32(
            ui,
            "Size",
            &mut self.world_terrain_stamp.width_tiles,
            &mut self.world_terrain_stamp.height_tiles,
        );
        ui.horizontal(|ui| {
            ui.label("Height delta");
            ui.add(egui::DragValue::new(&mut self.world_terrain_stamp.height_delta).speed(0.1));
        });
        if ui.button("Apply terrain stamp").clicked()
            && let Err(error) = self.apply_world_terrain_stamp_command()
        {
            self.world_creation.record_error(&error);
            tracing::error!(error = %error, "terrain stamp application failed");
        }
    }
}

fn terrain_text_field(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.text_edit_singleline(value);
    });
}

fn terrain_number_pair(ui: &mut egui::Ui, label: &str, first: &mut i32, second: &mut i32) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(egui::DragValue::new(first));
        ui.add(egui::DragValue::new(second));
    });
}

fn terrain_number_pair_u32(ui: &mut egui::Ui, label: &str, first: &mut u32, second: &mut u32) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(egui::DragValue::new(first).range(1..=512));
        ui.add(egui::DragValue::new(second).range(1..=512));
    });
}
