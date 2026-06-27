use std::{env, fs, path::PathBuf};

use litd_editor::{
    history::{EditorDocument, EditorObject, to_stable_ron},
    play::{PlayCameraRig, PlaySession},
};
use litd_engine::{
    EngineError,
    math::{Transform, Vec3},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let stats_path = env_path(
        "LITD_EDITOR_PLAY_FSV_STATS",
        "tmp/issue1141-editor-play-fsv.txt",
    );
    let session_path = env_path(
        "LITD_EDITOR_PLAY_FSV_SESSION",
        "tmp/issue1141-editor-play.ron",
    );

    let before = fixture_document("calyx-rev-1", 3.0)?;
    let mut session = PlaySession::start(&before, PlayCameraRig::TopDown)?;
    let mut after = fixture_document("calyx-rev-2", 8.0)?;
    after
        .objects
        .get_mut("unit_knight")
        .unwrap()
        .properties
        .insert("hot_reload".to_string(), "true".to_string());
    let hot_reload = session.hot_reload(&after)?;
    let invalid_play_code = match PlaySession::start(
        &EditorDocument::new("calyx://world/empty", "rev-empty")?,
        PlayCameraRig::TopDown,
    ) {
        Err(err @ EngineError::UiRenderInvalidConfig { .. }) => err.code(),
        other => panic!("expected UiRenderInvalidConfig, got {other:?}"),
    };

    write_text(&session_path, &to_stable_ron(&session)?)?;
    write_text(
        &stats_path,
        &format!(
            "state={:?}\n\
             generation={}\n\
             camera_rig={:?}\n\
             calyx_document_id={}\n\
             source_revision={}\n\
             sim_seed={}\n\
             spawned_bodies={}\n\
             snapshot_tick={}\n\
             snapshot_bodies={}\n\
             presentation_instances={}\n\
             visible_instance_ids={}\n\
             draw_batches={}\n\
             hot_reload_needed={}\n\
             changed_object_ids={}\n\
             old_fingerprint={}\n\
             new_fingerprint={}\n\
             session_file={}\n\
             session_file_bytes={}\n\
             invalid_play_code={}\n\
             window_opened=false\n\
             renderer_touched=false\n",
            session.state,
            session.generation,
            session.build.camera_rig,
            session.build.calyx_document_id,
            session.build.source_revision_id,
            session.build.sim_seed,
            session.build.spawned_bodies.len(),
            session.build.snapshot.tick,
            session.build.snapshot.bodies.len(),
            session.build.presentation.instances.len(),
            session
                .build
                .visible_instance_ids
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join("|"),
            session.build.draw_batches,
            hot_reload.needs_reload,
            hot_reload.changed_object_ids.join("|"),
            hot_reload.old_fingerprint,
            hot_reload.new_fingerprint,
            session_path.display(),
            fs::metadata(&session_path)?.len(),
            invalid_play_code,
        ),
    )?;
    println!("wrote editor play FSV stats to {}", stats_path.display());
    Ok(())
}

fn fixture_document(revision: &str, x: f32) -> Result<EditorDocument, EngineError> {
    let mut document = EditorDocument::new("calyx://world/ashen-citadel", revision)?;
    document.upsert_object(
        EditorObject::new(
            "unit_knight",
            "Unit",
            None,
            Transform::from_translation(Vec3::new(x, 0.0, -6.0)),
        )
        .with_property("faction", "Dawnward"),
    )?;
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
