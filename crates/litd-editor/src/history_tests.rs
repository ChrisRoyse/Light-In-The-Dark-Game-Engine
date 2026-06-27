use super::*;
use litd_engine::math::{Transform, Vec3};

#[test]
fn selection_copy_and_paste_are_stable() {
    let mut document = fixture_document();
    let mut selection = SelectionSet::default();
    selection.select_many(["unit_knight", "vfx_fire"]);

    let clipboard = copy_selection(&document, &selection).unwrap();
    let pasted = paste_clipboard(&mut document, &clipboard, "_copy").unwrap();
    let first = to_stable_ron(&document).unwrap();
    let second = to_stable_ron(&document).unwrap();

    assert_eq!(clipboard.objects.len(), 2);
    assert_eq!(pasted, vec!["unit_knight_copy", "vfx_fire_copy"]);
    assert_eq!(document.objects.len(), 5);
    assert_eq!(first, second);
}

#[test]
fn undo_and_redo_restore_document_mementos() {
    let before = fixture_document();
    let mut after = before.clone();
    after.revision_id = "calyx-rev-2".to_string();
    after
        .objects
        .get_mut("unit_knight")
        .unwrap()
        .transform
        .translation
        .x = 8.0;
    let mut document = after.clone();
    let mut history = UndoRedoStack::new(8).unwrap();
    history
        .record("move knight", before.clone(), after)
        .unwrap();

    assert_eq!(
        history.undo(&mut document).unwrap(),
        Some("move knight".to_string())
    );
    assert_eq!(document, before);
    assert_eq!(
        history.redo(&mut document).unwrap(),
        Some("move knight".to_string())
    );
    assert_eq!(document.revision_id, "calyx-rev-2");
}

#[test]
fn autosave_record_carries_calyx_ids_and_fingerprint() {
    let document = fixture_document();
    let record = autosave_record(&document, true).unwrap();

    assert_eq!(record.calyx_document_id, "calyx://world/ashen-citadel");
    assert_eq!(record.calyx_revision_id, "calyx-rev-1");
    assert!(record.pending_changes);
    assert_eq!(record.stable_fingerprint.len(), 16);
    assert!(record.stable_ron.contains("unit_knight"));
}

#[test]
fn invalid_history_config_fails_loud() {
    match UndoRedoStack::new(0) {
        Err(EngineError::UiRenderInvalidConfig { field, .. }) => {
            assert!(field.contains("history.max_entries"));
        }
        other => panic!("expected UiRenderInvalidConfig, got {other:?}"),
    }
}

fn fixture_document() -> EditorDocument {
    let mut document = EditorDocument::new("calyx://world/ashen-citadel", "calyx-rev-1").unwrap();
    document
        .upsert_object(EditorObject::new(
            "world",
            "World",
            None,
            Transform::IDENTITY,
        ))
        .unwrap();
    document
        .upsert_object(
            EditorObject::new(
                "unit_knight",
                "Unit",
                Some("world".to_string()),
                Transform::from_translation(Vec3::new(3.0, 0.0, -6.0)),
            )
            .with_property("faction", "Dawnward"),
        )
        .unwrap();
    document
        .upsert_object(EditorObject::new(
            "vfx_fire",
            "Vfx",
            Some("unit_knight".to_string()),
            Transform::from_translation(Vec3::new(3.0, 2.0, -6.0)),
        ))
        .unwrap();
    document
}
