use super::*;
use crate::{
    asset_products::assign_vault_model_to_unit,
    asset_vault::AssetVaultCatalog,
    history::{EditorDocument, EditorObject},
};
use litd_engine::math::{Transform, Vec3};

#[test]
fn play_session_builds_sim_snapshot_and_presentation() {
    let document = fixture_document();
    let session = PlaySession::start(&document, PlayCameraRig::TopDown).unwrap();

    assert_eq!(session.state, PlaySessionState::Running);
    assert_eq!(session.build.spawned_bodies.len(), 1);
    assert_eq!(session.build.snapshot.bodies.len(), 1);
    assert_eq!(session.build.presentation.instances.len(), 1);
    assert!(
        session.build.presentation.instances[0]
            .render_instance
            .mesh_id
            .contains("litd.asset.quaternius")
    );
    assert_eq!(session.build.visible_instance_ids, vec![1]);
}

#[test]
fn hot_reload_rebuilds_when_document_fingerprint_changes() {
    let mut document = fixture_document();
    let mut session = PlaySession::start(&document, PlayCameraRig::TopDown).unwrap();
    document.revision_id = "calyx-rev-2".to_string();
    document
        .objects
        .get_mut("unit_knight")
        .unwrap()
        .transform
        .translation
        .x = 8.0;

    let plan = session.hot_reload(&document).unwrap();

    assert!(plan.needs_reload);
    assert_eq!(plan.changed_object_ids, vec!["unit_knight"]);
    assert_eq!(session.generation, 1);
    assert_eq!(session.source_document.revision_id, "calyx-rev-2");
    assert_eq!(session.build.source_revision_id, "calyx-rev-2");
}

#[test]
fn camera_rig_switch_rebuilds_artifact_without_mocking_document() {
    let document = fixture_document();
    let mut session = PlaySession::start(&document, PlayCameraRig::TopDown).unwrap();

    session.set_camera_rig(PlayCameraRig::OverShoulder).unwrap();

    assert_eq!(session.generation, 1);
    assert_eq!(session.build.camera_rig, PlayCameraRig::OverShoulder);
    assert_eq!(session.build.spawned_bodies.len(), 1);
    assert_eq!(session.build.visible_instance_ids, vec![1]);
}

#[test]
fn play_build_requires_a_unit() {
    let document = EditorDocument::new("calyx://world/empty", "rev-1").unwrap();
    match PlaySession::start(&document, PlayCameraRig::TopDown) {
        Err(EngineError::UiRenderInvalidConfig { field, .. }) => {
            assert!(field.contains("document.units"));
        }
        other => panic!("expected UiRenderInvalidConfig, got {other:?}"),
    }
}

fn fixture_document() -> EditorDocument {
    let mut document = EditorDocument::new("calyx://world/ashen-citadel", "calyx-rev-1").unwrap();
    document
        .upsert_object(
            EditorObject::new(
                "unit_knight",
                "Unit",
                None,
                Transform::from_translation(Vec3::new(3.0, 0.0, -6.0)),
            )
            .with_property("faction", "Dawnward"),
        )
        .unwrap();
    let record = AssetVaultCatalog::load_default()
        .unwrap()
        .records()
        .iter()
        .find(|record| {
            record.relative_path == "sources/quaternius/game-kit/medievaldungeon/FBX/Rock1.fbx"
        })
        .cloned()
        .unwrap();
    assign_vault_model_to_unit(&mut document, "unit_knight", &record).unwrap();
    document
}
