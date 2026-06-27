use std::{env, fs, path::PathBuf};

use litd_editor::history::{
    EditorDocument, EditorObject, SelectionSet, UndoRedoStack, autosave_record, copy_selection,
    paste_clipboard, stable_fingerprint, to_stable_ron,
};
use litd_engine::{
    EngineError,
    math::{Transform, Vec3},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let stats_path = env_path(
        "LITD_EDITOR_HISTORY_FSV_STATS",
        "tmp/issue1140-editor-history-fsv.txt",
    );
    let document_path = env_path(
        "LITD_EDITOR_HISTORY_FSV_DOCUMENT",
        "tmp/issue1140-editor-document.ron",
    );
    let autosave_path = env_path(
        "LITD_EDITOR_HISTORY_FSV_AUTOSAVE",
        "tmp/issue1140-editor-autosave.ron",
    );

    let mut document = fixture_document()?;
    let initial_hash = stable_fingerprint(&document)?;
    let mut selection = SelectionSet::default();
    selection.select_many(["unit_knight", "vfx_fire"]);
    let clipboard = copy_selection(&document, &selection)?;
    let before_paste = document.clone();
    let pasted_ids = paste_clipboard(&mut document, &clipboard, "_copy")?;
    document.revision_id = "calyx-rev-2".to_string();
    let after_paste = document.clone();

    let mut history = UndoRedoStack::new(8)?;
    history.record("paste selected objects", before_paste, after_paste.clone())?;
    let before_move = document.clone();
    document
        .objects
        .get_mut("unit_knight")
        .expect("fixture has unit_knight")
        .transform
        .translation
        .x = 8.0;
    document.revision_id = "calyx-rev-3".to_string();
    let after_move = document.clone();
    history.record("move unit_knight", before_move, after_move)?;

    let moved_hash = stable_fingerprint(&document)?;
    let undo_label = history.undo(&mut document)?.unwrap_or_default();
    let undo_hash = stable_fingerprint(&document)?;
    let redo_label = history.redo(&mut document)?.unwrap_or_default();
    let redo_hash = stable_fingerprint(&document)?;
    let stable_a = to_stable_ron(&document)?;
    let stable_b = to_stable_ron(&document)?;
    let autosave = autosave_record(&document, true)?;
    let invalid_history_code = match UndoRedoStack::new(0) {
        Err(err @ EngineError::UiRenderInvalidConfig { .. }) => err.code(),
        other => panic!("expected UiRenderInvalidConfig, got {other:?}"),
    };

    write_text(&document_path, &stable_a)?;
    write_text(&autosave_path, &to_stable_ron(&autosave)?)?;
    write_text(
        &stats_path,
        &format!(
            "calyx_document_id={}\n\
             initial_revision=calyx-rev-1\n\
             final_revision={}\n\
             initial_object_count=3\n\
             selection_count={}\n\
             selection_ids={}\n\
             clipboard_object_count={}\n\
             clipboard_fingerprint={}\n\
             pasted_ids={}\n\
             object_count_after_paste=5\n\
             undo_label={}\n\
             redo_label={}\n\
             undo_depth={}\n\
             redo_depth={}\n\
             initial_hash={}\n\
             moved_hash={}\n\
             undo_hash={}\n\
             redo_hash={}\n\
             stable_serialization_match={}\n\
             autosave_calyx_document_id={}\n\
             autosave_revision={}\n\
             autosave_pending_changes={}\n\
             autosave_fingerprint={}\n\
             document_file={}\n\
             document_file_bytes={}\n\
             autosave_file={}\n\
             autosave_file_bytes={}\n\
             invalid_history_code={}\n\
             window_opened=false\n\
             renderer_touched=false\n",
            document.calyx_document_id,
            document.revision_id,
            selection.selected_ids.len(),
            selection.summary(),
            clipboard.objects.len(),
            clipboard.fingerprint,
            pasted_ids.join("|"),
            undo_label,
            redo_label,
            history.undo.len(),
            history.redo.len(),
            initial_hash,
            moved_hash,
            undo_hash,
            redo_hash,
            stable_a == stable_b,
            autosave.calyx_document_id,
            autosave.calyx_revision_id,
            autosave.pending_changes,
            autosave.stable_fingerprint,
            document_path.display(),
            fs::metadata(&document_path)?.len(),
            autosave_path.display(),
            fs::metadata(&autosave_path)?.len(),
            invalid_history_code,
        ),
    )?;
    println!("wrote editor history FSV stats to {}", stats_path.display());
    Ok(())
}

fn fixture_document() -> Result<EditorDocument, EngineError> {
    let mut document = EditorDocument::new("calyx://world/ashen-citadel", "calyx-rev-1")?;
    document.upsert_object(
        EditorObject::new("world", "World", None, Transform::IDENTITY)
            .with_property("name", "Ashen Citadel"),
    )?;
    document.upsert_object(
        EditorObject::new(
            "unit_knight",
            "Unit",
            Some("world".to_string()),
            Transform::from_translation(Vec3::new(3.0, 0.0, -6.0)),
        )
        .with_property("faction", "Dawnward")
        .with_property("health", "250"),
    )?;
    document.upsert_object(EditorObject::new(
        "vfx_fire",
        "Vfx",
        Some("unit_knight".to_string()),
        Transform::from_translation(Vec3::new(3.0, 2.0, -6.0)),
    ))?;
    Ok(document)
}

fn env_path(name: &str, default_path: &str) -> PathBuf {
    env::var(name)
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(default_path))
}

fn write_text(path: &PathBuf, text: &str) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text)?;
    Ok(())
}
