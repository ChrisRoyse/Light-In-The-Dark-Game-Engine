use litd_editor::{
    asset_products::assign_vault_model_to_unit,
    asset_vault::AssetVaultCatalog,
    history::{EditorDocument, EditorObject},
    play::{PlayCameraRig, PlaySession, PlaySessionState},
    shell::WorldViewCameraState,
};
use litd_engine::math::{Transform, Vec3};

use super::*;

const PLAYTEST_UNIT_MODEL_RELATIVE_PATH: &str =
    "sources/quaternius/game-kit/medievaldungeon/FBX/Rock1.fbx";

pub(super) const PLAY_CAMERA_RIGS: [PlayCameraRig; 4] = [
    PlayCameraRig::TopDown,
    PlayCameraRig::Isometric,
    PlayCameraRig::OverShoulder,
    PlayCameraRig::FirstPerson,
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct PlayEditSnapshot {
    pub camera: WorldViewCameraState,
    pub selected_asset: usize,
}

impl EditorShellRuntime {
    pub(crate) fn toggle_playtest(&mut self) -> Result<(), EngineError> {
        if self.play_session.is_some() {
            self.stop_playtest()
        } else {
            self.start_playtest()
        }
    }

    pub(crate) fn set_play_camera_rig(&mut self, rig: PlayCameraRig) -> Result<(), EngineError> {
        if self.play_camera_rig == rig {
            return Ok(());
        }
        self.play_camera_rig = rig;
        let Some(session) = self.play_session.as_mut() else {
            return Ok(());
        };
        session.set_camera_rig(rig)?;
        let camera = play_camera_for_rig(rig, play_camera_anchor(session)?)?;
        let mut next = self.plan.clone();
        next.viewport.camera = camera;
        next.validate()?;
        self.plan = next;
        self.play_rig_switch_count = self.play_rig_switch_count.saturating_add(1);
        tracing::info!(
            rig = ?rig,
            camera = %camera_summary(camera),
            generation = session.generation,
            "playtest camera rig switched"
        );
        Ok(())
    }

    pub(crate) fn play_camera_rig(&self) -> PlayCameraRig {
        self.play_camera_rig
    }

    pub(crate) fn play_running(&self) -> bool {
        self.play_session
            .as_ref()
            .map(|session| session.state == PlaySessionState::Running)
            .unwrap_or(false)
    }

    pub(crate) fn play_state_label(&self) -> &'static str {
        if self.play_running() {
            "Running"
        } else {
            "Stopped"
        }
    }

    pub(crate) fn play_session_summary(&self) -> String {
        self.play_session
            .as_ref()
            .map(|session| {
                format!(
                    "generation={};bodies={};visible_instances={};draw_batches={};document={};revision={}",
                    session.generation,
                    session.build.spawned_bodies.len(),
                    session.build.visible_instance_ids.len(),
                    session.build.draw_batches,
                    session.build.calyx_document_id,
                    session.build.source_revision_id
                )
            })
            .unwrap_or_else(|| "none".to_string())
    }

    pub(crate) fn saved_edit_snapshot_summary(&self) -> String {
        self.saved_edit_snapshot
            .map(|snapshot| {
                format!(
                    "camera={};selected_asset={}",
                    camera_summary(snapshot.camera),
                    snapshot.selected_asset
                )
            })
            .unwrap_or_else(|| "none".to_string())
    }

    pub(crate) fn selected_asset_index(&self) -> usize {
        self.selected_asset
    }

    pub(crate) fn snap_to_game_camera(&mut self) -> Result<(), EngineError> {
        let document = self.play_document_from_vault()?;
        let session = PlaySession::start(&document, self.play_camera_rig)?;
        let camera = play_camera_for_rig(self.play_camera_rig, play_camera_anchor(&session)?)?;
        let mut next = self.plan.clone();
        next.viewport.camera = camera;
        next.validate()?;
        self.plan = next;
        self.shell_state.save_plan(&self.plan)?;
        tracing::info!(
            rig = ?self.play_camera_rig,
            camera = %camera_summary(camera),
            generation = session.generation,
            "viewport snapped to game camera"
        );
        Ok(())
    }

    fn start_playtest(&mut self) -> Result<(), EngineError> {
        if self.play_session.is_some() || self.saved_edit_snapshot.is_some() {
            return invalid_shell_runtime(
                "play.start",
                "cannot start Playtest while an existing session snapshot is active",
            );
        }
        let snapshot = PlayEditSnapshot {
            camera: self.plan.viewport.camera,
            selected_asset: self.selected_asset,
        };
        let document = self.play_document_from_vault()?;
        let session = PlaySession::start(&document, self.play_camera_rig)?;
        let camera = play_camera_for_rig(self.play_camera_rig, play_camera_anchor(&session)?)?;
        let mut next = self.plan.clone();
        next.viewport.camera = camera;
        next.validate()?;

        self.plan = next;
        self.saved_edit_snapshot = Some(snapshot);
        self.play_session = Some(session);
        self.play_transition_count = self.play_transition_count.saturating_add(1);
        let selected_asset = self.selected_asset_entry().label.clone();
        tracing::info!(
            rig = ?self.play_camera_rig,
            camera = %camera_summary(camera),
            selected_asset = %selected_asset,
            "playtest started and viewport snapped to runtime camera"
        );
        Ok(())
    }

    fn stop_playtest(&mut self) -> Result<(), EngineError> {
        let Some(snapshot) = self.saved_edit_snapshot.take() else {
            return invalid_shell_runtime("play.stop", "missing saved edit camera snapshot");
        };
        let Some(session) = self.play_session.take() else {
            self.saved_edit_snapshot = Some(snapshot);
            return invalid_shell_runtime("play.stop", "missing running Playtest session");
        };
        if snapshot.selected_asset >= self.asset_entries.len() {
            self.play_session = Some(session);
            self.saved_edit_snapshot = Some(snapshot);
            return invalid_shell_runtime(
                "play.stop.selected_asset",
                format!(
                    "saved selected asset index {} exceeds asset entry count {}",
                    snapshot.selected_asset,
                    self.asset_entries.len()
                ),
            );
        }
        let mut next = self.plan.clone();
        next.viewport.camera = snapshot.camera;
        next.validate()?;
        self.plan = next;
        self.selected_asset = snapshot.selected_asset;
        self.shell_state.save_plan(&self.plan)?;
        self.play_transition_count = self.play_transition_count.saturating_add(1);
        tracing::info!(
            restored_camera = %camera_summary(snapshot.camera),
            restored_selected_asset = self.selected_asset,
            final_generation = session.generation,
            "playtest stopped and exact edit view restored"
        );
        Ok(())
    }

    fn play_document_from_vault(&self) -> Result<EditorDocument, EngineError> {
        let catalog = AssetVaultCatalog::load_default_cached()?;
        let record = catalog
            .records()
            .iter()
            .find(|record| {
                record.source == "quaternius"
                    && record.relative_path == PLAYTEST_UNIT_MODEL_RELATIVE_PATH
            })
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.shell.runtime.play.asset".to_string(),
                reason: format!(
                    "required Playtest unit model {} is absent from the real asset vault",
                    PLAYTEST_UNIT_MODEL_RELATIVE_PATH
                ),
            })?;
        let mut document = EditorDocument::new(
            "calyx://world/editor-shell-playtest",
            "editor-playtest-rev-1",
        )?;
        document.upsert_object(
            EditorObject::new(
                "unit_playtest_hero",
                "Unit",
                None,
                Transform::from_translation(Vec3::new(3.0, 0.0, -6.0)),
            )
            .with_property("faction", "Dawnward"),
        )?;
        assign_vault_model_to_unit(&mut document, "unit_playtest_hero", record)?;
        Ok(document)
    }
}

pub(super) fn play_camera_rig_label(rig: PlayCameraRig) -> &'static str {
    match rig {
        PlayCameraRig::TopDown => "Top-down",
        PlayCameraRig::Isometric => "Isometric",
        PlayCameraRig::OverShoulder => "Over-shoulder",
        PlayCameraRig::FirstPerson => "First-person",
    }
}

fn play_camera_anchor(session: &PlaySession) -> Result<Vec3, EngineError> {
    session
        .source_document
        .objects
        .values()
        .filter(|object| object.kind == "Unit")
        .min_by(|a, b| a.id.cmp(&b.id))
        .map(|object| object.transform.translation)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.shell.runtime.play.camera_anchor".to_string(),
            reason: "running Playtest document has no Unit camera anchor".to_string(),
        })
}

fn play_camera_for_rig(
    rig: PlayCameraRig,
    anchor: Vec3,
) -> Result<WorldViewCameraState, EngineError> {
    let camera = match rig {
        PlayCameraRig::TopDown => WorldViewCameraState {
            target_world: anchor,
            distance: 104.0,
            yaw_degrees: 0.0,
            pitch_degrees: -82.0,
        },
        PlayCameraRig::Isometric => WorldViewCameraState {
            target_world: anchor,
            distance: 132.0,
            yaw_degrees: 45.0,
            pitch_degrees: -55.0,
        },
        PlayCameraRig::OverShoulder => WorldViewCameraState {
            target_world: anchor + Vec3::new(0.0, 12.0, 40.0),
            distance: 28.0,
            yaw_degrees: 0.0,
            pitch_degrees: -15.0,
        },
        PlayCameraRig::FirstPerson => WorldViewCameraState {
            target_world: anchor + Vec3::new(0.0, 7.0, 70.0),
            distance: 1.0,
            yaw_degrees: 0.0,
            pitch_degrees: -2.0,
        },
    };
    camera.validate()?;
    Ok(camera)
}

fn camera_summary(camera: WorldViewCameraState) -> String {
    format!(
        "target={:.1},{:.1},{:.1};distance={:.1};yaw={:.1};pitch={:.1}",
        camera.target_world.x,
        camera.target_world.y,
        camera.target_world.z,
        camera.distance,
        camera.yaw_degrees,
        camera.pitch_degrees
    )
}
