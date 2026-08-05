use egui::RichText;
use litd_editor::{
    history::{EditorNamedCamera, stable_fingerprint},
    play::{PlayCameraConfig, PlayCameraRig},
    world_creation::{parse_world_record, validate_world_record, write_world_record},
};
use litd_engine::{EngineError, math::Vec3};

use super::*;

#[derive(Debug, Clone)]
pub(super) struct WorldCameraDraft {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) kind: String,
    pub(super) look_at_x: f32,
    pub(super) look_at_y: f32,
    pub(super) look_at_z: f32,
    pub(super) distance: f32,
    pub(super) yaw_degrees: f32,
    pub(super) pitch_degrees: f32,
    pub(super) fov_degrees: f32,
}

impl Default for WorldCameraDraft {
    fn default() -> Self {
        Self {
            id: "camera_1".to_string(),
            name: "Top Down Overview".to_string(),
            kind: "top_down".to_string(),
            look_at_x: 8.0,
            look_at_y: 0.0,
            look_at_z: 8.0,
            distance: 28.0,
            yaw_degrees: 0.0,
            pitch_degrees: -55.0,
            fov_degrees: 55.0,
        }
    }
}

impl EditorShellRuntime {
    pub(crate) fn apply_world_camera_command(&mut self) -> Result<(), EngineError> {
        self.verify_created_world_command()?;
        let mut updated = self
            .world_creation
            .active_record
            .as_ref()
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.world.camera.active_world".to_string(),
                reason: "world persistence verification produced no active record".to_string(),
            })?
            .clone();
        let draft = self.world_camera.clone();
        let kind = draft.kind.trim().to_ascii_lowercase();
        let mut config = PlayCameraConfig::preset(if kind == "cinematic" {
            PlayCameraRig::OverShoulder
        } else if kind == "top_down" {
            PlayCameraRig::TopDown
        } else {
            return Err(EngineError::UiRenderInvalidConfig {
                field: "editor.world.camera.kind".to_string(),
                reason: "camera kind must be top_down or cinematic".to_string(),
            });
        });
        config.distance = draft.distance;
        config.yaw_degrees = draft.yaw_degrees;
        config.pitch_degrees = draft.pitch_degrees;
        config.fov_degrees = draft.fov_degrees;
        let look_at = Vec3::new(draft.look_at_x, draft.look_at_y, draft.look_at_z);
        let camera = if kind == "cinematic" {
            EditorNamedCamera::cinematic(draft.id.trim(), draft.name.trim(), config, look_at)
        } else {
            EditorNamedCamera::new(
                draft.id.trim(),
                draft.name.trim(),
                litd_editor::history::EditorCameraKind::TopDown,
                config,
                look_at,
            )
        };
        updated.document.upsert_named_camera(camera)?;
        updated.document.validate()?;
        updated.document_fingerprint = stable_fingerprint(&updated.document)?;
        updated.summary = format!(
            "{}; named_cameras={}",
            updated.summary,
            updated.document.named_cameras.len()
        );
        validate_world_record(&updated)?;
        let readback = write_world_record(&self.world_creation.aster_dir, &updated)?;
        let parsed = parse_world_record(&readback.bytes)?;
        if parsed.document_fingerprint != updated.document_fingerprint {
            return Err(EngineError::UiRenderInvalidConfig {
                field: "editor.world.camera.readback".to_string(),
                reason: format!(
                    "camera readback fingerprint drifted: expected={} actual={}",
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
            "camera:{}:{}",
            draft.id.trim(),
            updated.document_fingerprint
        );
        self.world_creation.last_error.clear();
        Ok(())
    }

    pub(super) fn world_camera_controls(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.label(RichText::new("Named camera").strong().color(GOLD));
        camera_text_field(ui, "Id", &mut self.world_camera.id);
        camera_text_field(ui, "Name", &mut self.world_camera.name);
        camera_text_field(ui, "Kind", &mut self.world_camera.kind);
        camera_number_triplet(
            ui,
            "Look at",
            &mut self.world_camera.look_at_x,
            &mut self.world_camera.look_at_y,
            &mut self.world_camera.look_at_z,
        );
        camera_number_field(ui, "Distance", &mut self.world_camera.distance, 0.25);
        camera_number_field(ui, "Yaw", &mut self.world_camera.yaw_degrees, 1.0);
        camera_number_field(ui, "Pitch", &mut self.world_camera.pitch_degrees, 1.0);
        camera_number_field(ui, "FOV", &mut self.world_camera.fov_degrees, 1.0);
        if ui.button("Apply named camera").clicked()
            && let Err(error) = self.apply_world_camera_command()
        {
            self.world_creation.record_error(&error);
            tracing::error!(error = %error, "named camera application failed");
        }
    }
}

fn camera_text_field(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.horizontal(|ui| {
        ui.set_min_width(84.0);
        ui.label(RichText::new(label).color(TEXT_DIM));
        ui.text_edit_singleline(value);
    });
}

fn camera_number_triplet(ui: &mut egui::Ui, label: &str, x: &mut f32, y: &mut f32, z: &mut f32) {
    ui.horizontal(|ui| {
        ui.set_min_width(84.0);
        ui.label(RichText::new(label).color(TEXT_DIM));
        ui.add(egui::DragValue::new(x).speed(0.25));
        ui.add(egui::DragValue::new(y).speed(0.25));
        ui.add(egui::DragValue::new(z).speed(0.25));
    });
}

fn camera_number_field(ui: &mut egui::Ui, label: &str, value: &mut f32, speed: f32) {
    ui.horizontal(|ui| {
        ui.set_min_width(84.0);
        ui.label(RichText::new(label).color(TEXT_DIM));
        ui.add(egui::DragValue::new(value).speed(speed));
    });
}
