//! Live Trigger Project controls over the owning LitdWorld project.

use std::path::PathBuf;

use egui::RichText;
use litd_editor::mcp_project_tools::{
    LitdWorldArchiveReadback, read_litdworld_project, write_litdworld_archive,
};

use super::{ERROR, EditorShellRuntime, GOOD, TEXT_DIM};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TriggerProjectFileState {
    pub(super) path_input: String,
    pub(super) opened_path: Option<PathBuf>,
    pub(super) dirty: bool,
}

impl Default for TriggerProjectFileState {
    fn default() -> Self {
        Self {
            path_input: "editor-shell.litdworld".to_string(),
            opened_path: None,
            dirty: true,
        }
    }
}

pub(super) fn project_file_controls(ui: &mut egui::Ui, runtime: &mut EditorShellRuntime) {
    let mut save_requested = false;
    let mut open_requested = false;
    let mut reopen_requested = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("LitdWorld project file")
                .size(10.0)
                .color(TEXT_DIM),
        );
        ui.add(
            egui::TextEdit::singleline(&mut runtime.trigger_editor_file.path_input)
                .desired_width(220.0),
        );
        if ui.small_button("Save").clicked() {
            save_requested = true;
        }
        let open_label = if runtime.trigger_editor_file.dirty {
            "Open / discard edits"
        } else {
            "Open"
        };
        if ui.small_button(open_label).clicked() {
            open_requested = true;
        }
        let reopen_label = if runtime.trigger_editor_file.dirty {
            "Reopen / discard edits"
        } else {
            "Reopen"
        };
        if ui
            .add_enabled(
                runtime.trigger_editor_file.opened_path.is_some(),
                egui::Button::new(reopen_label).small(),
            )
            .clicked()
        {
            reopen_requested = true;
        }
        ui.label(
            RichText::new(if runtime.trigger_editor_file.dirty {
                "unsaved"
            } else {
                "saved"
            })
            .size(10.0)
            .color(if runtime.trigger_editor_file.dirty {
                ERROR
            } else {
                GOOD
            }),
        );
    });
    if save_requested {
        save_project(runtime);
    } else if open_requested {
        open_project(runtime);
    } else if reopen_requested {
        reopen_project(runtime);
    }
}

pub(super) fn save_project(runtime: &mut EditorShellRuntime) {
    let Some(path) = input_path(runtime, "save") else {
        return;
    };
    if let Err(error) = runtime.trigger_editor_project.synchronize() {
        persistence_failure(runtime, "save", &path, error.to_string());
        return;
    }
    let result = write_litdworld_archive(&path, runtime.trigger_editor_project.world_project());
    match result {
        Ok(readback) => adopt_saved_readback(runtime, path, "saved", readback),
        Err(error) => persistence_failure(runtime, "save", &path, error.to_string()),
    }
}

pub(super) fn open_project(runtime: &mut EditorShellRuntime) {
    let Some(path) = input_path(runtime, "open") else {
        return;
    };
    load_project(runtime, path, "opened");
}

pub(super) fn reopen_project(runtime: &mut EditorShellRuntime) {
    let Some(path) = runtime.trigger_editor_file.opened_path.clone() else {
        persistence_failure(
            runtime,
            "reopen",
            &PathBuf::new(),
            "no Trigger Project has been saved or opened".to_string(),
        );
        return;
    };
    load_project(runtime, path, "reopened");
}

fn load_project(runtime: &mut EditorShellRuntime, path: PathBuf, verb: &str) {
    match read_litdworld_project(&path).and_then(
        crate::main_editor_ui::main_editor_trigger_owned_project::OwnedTriggerEditorProject::from_world_project,
    ) {
        Ok(project) => {
            runtime.trigger_editor_project = project;
            runtime.trigger_editor_selected_graph = 0;
            runtime.trigger_editor_generation = runtime.trigger_editor_generation.wrapping_add(1);
            runtime.trigger_editor_file.path_input = path.display().to_string();
            runtime.trigger_editor_file.opened_path = Some(path);
            runtime.trigger_editor_file.dirty = false;
            runtime.trigger_editor_last_action =
                format!("{verb} LitdWorld project with owned TriggerEditor state");
        }
        Err(error) => persistence_failure(runtime, verb, &path, error.to_string()),
    }
}

fn input_path(runtime: &mut EditorShellRuntime, operation: &str) -> Option<PathBuf> {
    let raw = runtime.trigger_editor_file.path_input.trim();
    if raw.is_empty() {
        persistence_failure(
            runtime,
            operation,
            &PathBuf::new(),
            "Trigger Project path must not be empty".to_string(),
        );
        return None;
    }
    Some(PathBuf::from(raw))
}

fn readback_status(verb: &str, readback: &LitdWorldArchiveReadback) -> String {
    format!(
        "{verb} LitdWorld project {} ({} bytes, sha256={})",
        readback.path, readback.bytes, readback.sha256
    )
}

fn adopt_saved_readback(
    runtime: &mut EditorShellRuntime,
    path: PathBuf,
    verb: &str,
    readback: LitdWorldArchiveReadback,
) {
    runtime.trigger_editor_file.path_input = readback.path.clone();
    runtime.trigger_editor_file.opened_path = Some(path);
    runtime.trigger_editor_file.dirty = false;
    runtime.trigger_editor_last_action = readback_status(verb, &readback);
}

fn persistence_failure(
    runtime: &mut EditorShellRuntime,
    operation: &str,
    path: &PathBuf,
    error: String,
) {
    runtime.trigger_editor_last_action = format!("Trigger Project {operation} failed: {error}");
    tracing::error!(
        operation,
        path = %path.display(),
        error = %error,
        "Trigger Project persistence failed"
    );
}

#[cfg(test)]
mod tests {
    use litd_engine::test_temp::TestTempDir;

    use super::*;
    use crate::main_editor_ui::EditorShellRuntime;

    #[test]
    fn save_then_reopen_restores_project_and_clears_dirty_state() {
        let root = TestTempDir::new("trigger-project-ui-save-reopen");
        let path = root.path().join("project.litdworld");
        let mut runtime = EditorShellRuntime::new(1920, 1080).expect("runtime");
        runtime.trigger_editor_file.path_input = path.display().to_string();

        save_project(&mut runtime);

        assert!(path.is_file());
        assert!(!runtime.trigger_editor_file.dirty);
        assert_eq!(
            runtime.trigger_editor_file.opened_path.as_ref(),
            Some(&path)
        );
        let world_readback = read_litdworld_project(&path).expect("owned world readback");
        assert_eq!(
            world_readback.trigger_editor_project.as_ref(),
            Some(&*runtime.trigger_editor_project)
        );
        assert!(
            world_readback
                .trigger_association_fingerprint
                .as_deref()
                .is_some_and(|fingerprint| !fingerprint.is_empty())
        );
        let saved = runtime.trigger_editor_project.clone();
        runtime.trigger_editor_project.graphs[0].enabled = false;
        runtime.mark_trigger_editor_dirty();
        assert!(runtime.trigger_editor_file.dirty);

        reopen_project(&mut runtime);

        assert_eq!(runtime.trigger_editor_project, saved);
        assert!(!runtime.trigger_editor_file.dirty);
        assert!(runtime.trigger_editor_last_action.starts_with("reopened"));
    }

    #[test]
    fn open_adopts_strict_readback_and_authoritative_path() {
        let root = TestTempDir::new("trigger-project-ui-open");
        let path = root.path().join("project.litdworld");
        let mut seeded = EditorShellRuntime::new(1920, 1080).expect("seed runtime");
        seeded.trigger_editor_project.graphs[0].display_name = "Opened Project".to_string();
        seeded.trigger_editor_file.path_input = path.display().to_string();
        save_project(&mut seeded);
        let expected = seeded.trigger_editor_project.clone();
        let mut runtime = EditorShellRuntime::new(1920, 1080).expect("runtime");
        runtime.trigger_editor_project.graphs[0].display_name = "Unsaved".to_string();
        runtime.mark_trigger_editor_dirty();
        runtime.trigger_editor_file.path_input = path.display().to_string();

        open_project(&mut runtime);

        assert_eq!(runtime.trigger_editor_project, expected);
        assert_eq!(
            runtime.trigger_editor_file.opened_path.as_ref(),
            Some(&path)
        );
        assert!(!runtime.trigger_editor_file.dirty);
        assert!(runtime.trigger_editor_last_action.starts_with("opened"));
    }

    #[test]
    fn failed_open_preserves_live_project_and_file_state() {
        let root = TestTempDir::new("trigger-project-ui-failed-open");
        let missing = root.path().join("missing.litdworld");
        let mut runtime = EditorShellRuntime::new(1920, 1080).expect("runtime");
        runtime.trigger_editor_file.path_input = missing.display().to_string();
        let project_before = runtime.trigger_editor_project.clone();
        let file_before = runtime.trigger_editor_file.clone();
        let generation_before = runtime.trigger_editor_generation;

        open_project(&mut runtime);

        assert_eq!(runtime.trigger_editor_project, project_before);
        assert_eq!(runtime.trigger_editor_file, file_before);
        assert_eq!(runtime.trigger_editor_generation, generation_before);
        assert!(
            runtime
                .trigger_editor_last_action
                .contains("Trigger Project open failed")
        );
    }

    #[test]
    fn empty_path_and_reopen_without_source_fail_loud_without_mutation() {
        let mut runtime = EditorShellRuntime::new(1920, 1080).expect("runtime");
        runtime.trigger_editor_file.path_input.clear();
        let project_before = runtime.trigger_editor_project.clone();
        let file_before = runtime.trigger_editor_file.clone();

        save_project(&mut runtime);
        assert!(
            runtime
                .trigger_editor_last_action
                .contains("must not be empty")
        );
        assert_eq!(runtime.trigger_editor_project, project_before);
        assert_eq!(runtime.trigger_editor_file, file_before);

        reopen_project(&mut runtime);
        assert!(
            runtime
                .trigger_editor_last_action
                .contains("no Trigger Project")
        );
        assert_eq!(runtime.trigger_editor_project, project_before);
        assert_eq!(runtime.trigger_editor_file, file_before);
    }
}
