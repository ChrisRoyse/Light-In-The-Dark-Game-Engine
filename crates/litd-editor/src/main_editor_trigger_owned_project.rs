use std::{
    collections::BTreeMap,
    ops::{Deref, DerefMut},
};

use litd_editor::{
    history::{EditorDocument, EditorObject, stable_fingerprint},
    mcp_project_tools::{
        LitdWorldProject, MCP_LITDWORLD_SCHEMA, MCP_LITDWORLD_SOURCE_OF_TRUTH,
        replace_project_trigger_association,
    },
    trigger_editor::TriggerEditorProject,
};
use litd_engine::{EngineError, math::Transform};

#[derive(Debug, Clone, PartialEq)]
pub(super) struct OwnedTriggerEditorProject {
    world_project: LitdWorldProject,
}

impl OwnedTriggerEditorProject {
    pub(super) fn new(trigger_project: TriggerEditorProject) -> Result<Self, EngineError> {
        let mut document = EditorDocument::new(
            "calyx://world/editor-shell-active-map",
            "editor-shell-active-map-rev-1",
        )?;
        document.upsert_object(EditorObject::new(
            "world",
            "World",
            None,
            Transform::IDENTITY,
        ))?;
        let document_fingerprint = stable_fingerprint(&document)?;
        let mut world_project = LitdWorldProject {
            schema: MCP_LITDWORLD_SCHEMA.to_string(),
            issue: 926,
            project_id: "editor-shell-active-map".to_string(),
            title: "Editor Shell Active Map".to_string(),
            version: "0.1.0".to_string(),
            tags: vec!["editor-shell".to_string(), "trigger-authoring".to_string()],
            source_of_truth: MCP_LITDWORLD_SOURCE_OF_TRUTH.to_string(),
            snapshot_label: "editor-shell-trigger-save".to_string(),
            document_fingerprint,
            document,
            trigger_editor_project: None,
            trigger_player_bindings: BTreeMap::new(),
            trigger_association_fingerprint: None,
        };
        replace_project_trigger_association(
            &mut world_project,
            Some(trigger_project),
            BTreeMap::new(),
        )?;
        Ok(Self { world_project })
    }

    pub(super) fn from_world_project(
        world_project: LitdWorldProject,
    ) -> Result<Self, EngineError> {
        if world_project.trigger_editor_project.is_none() {
            return Err(EngineError::UiRenderInvalidConfig {
                field: "editor.trigger_project.world_project".to_string(),
                reason: "opened LitdWorld project has no owned TriggerEditor project".to_string(),
            });
        }
        Ok(Self { world_project })
    }

    pub(super) fn synchronize(&mut self) -> Result<(), EngineError> {
        let trigger_project = self
            .world_project
            .trigger_editor_project
            .clone()
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.trigger_project.world_project".to_string(),
                reason: "live LitdWorld project lost its owned TriggerEditor project".to_string(),
            })?;
        let bindings = self.world_project.trigger_player_bindings.clone();
        replace_project_trigger_association(
            &mut self.world_project,
            Some(trigger_project),
            bindings,
        )
    }

    pub(super) fn world_project(&self) -> &LitdWorldProject {
        &self.world_project
    }
}

impl Deref for OwnedTriggerEditorProject {
    type Target = TriggerEditorProject;

    fn deref(&self) -> &Self::Target {
        self.world_project
            .trigger_editor_project
            .as_ref()
            .expect("OwnedTriggerEditorProject invariant")
    }
}

impl DerefMut for OwnedTriggerEditorProject {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.world_project
            .trigger_editor_project
            .as_mut()
            .expect("OwnedTriggerEditorProject invariant")
    }
}
