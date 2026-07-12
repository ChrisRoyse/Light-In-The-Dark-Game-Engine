use std::{
    fs,
    path::{Path, PathBuf},
};

use litd_engine::game_package::{
    LITD_LOCK_IN_POLICY, LITD_QUICK_SHARE_SCHEMA, LITD_RUNTIME_ID, RuntimePackageAssetRef,
    RuntimePackageEndpoint, RuntimePackageHostMode, compute_runtime_manifest_fingerprint,
    load_runtime_locked_package,
};
use serde_json::json;

use crate::runtime_audio::{RuntimeAudioStatus, build_runtime_audio_state_for_package};

#[test]
fn issue849_runtime_audio_package_cues_resolve_without_mutating_sim_document() {
    let root = test_root("plan");
    fs::create_dir_all(root.join("assets/audio")).unwrap();
    let package_path = root.join("issue849-audio.litdgame.json");
    let package = package_value("issue849audio", "assets/audio/spatial.wav").unwrap();
    fs::write(&package_path, serde_json::to_vec_pretty(&package).unwrap()).unwrap();
    let before = fs::read(&package_path).unwrap();

    let readback = load_runtime_locked_package(&package_path, "litd-game-cli").unwrap();
    let audio = build_runtime_audio_state_for_package(&readback).unwrap();
    let after = fs::read(&package_path).unwrap();

    assert_eq!(before, after);
    assert_eq!(audio.status, RuntimeAudioStatus::Ready);
    assert_eq!(audio.cue_count, 3);
    assert_eq!(audio.triggered_count, 0);
    assert_eq!(audio.cues[0].trigger_id, "trg_gate_open");
    assert_eq!(audio.cues[1].bus, litd_engine::audio::AudioBus::Music);
    assert_eq!(audio.cues[2].occlusion_factor, 0.25);
    println!(
        "ISSUE849_RUNTIME_AUDIO_PLAN_READBACK path={} cues={} status={:?} before_bytes={} after_bytes={}",
        package_path.display(),
        audio.cue_count,
        audio.status,
        before.len(),
        after.len()
    );
}

#[test]
fn issue869_editor_sound_emitters_resolve_as_runtime_audio_cues() {
    let root = test_root("issue869-editor-emitters");
    fs::create_dir_all(root.join("assets/audio")).unwrap();
    let package_path = root.join("issue869-audio.litdgame.json");
    let package =
        editor_emitter_package_value("issue869audio", "assets/audio/spatial.wav").unwrap();
    fs::write(&package_path, serde_json::to_vec_pretty(&package).unwrap()).unwrap();

    let readback = load_runtime_locked_package(&package_path, "litd-game-cli").unwrap();
    let audio = build_runtime_audio_state_for_package(&readback).unwrap();

    assert_eq!(audio.status, RuntimeAudioStatus::Ready);
    assert_eq!(audio.cue_count, 3);
    let crypt_gate = audio
        .cues
        .iter()
        .find(|cue| cue.cue_id == "snd_crypt_gate")
        .unwrap();
    let score = audio
        .cues
        .iter()
        .find(|cue| cue.cue_id == "snd_score")
        .unwrap();
    let cavern = audio
        .cues
        .iter()
        .find(|cue| cue.cue_id == "snd_cavern")
        .unwrap();
    assert_eq!(crypt_gate.trigger_id, "trg_crypt_gate");
    assert_eq!(crypt_gate.direction, [0.0, 0.0, -1.0]);
    assert_eq!(crypt_gate.cone_inner_degrees, 90.0);
    assert_eq!(score.bus, litd_engine::audio::AudioBus::Music);
    assert_eq!(cavern.occlusion_factor, 0.35);
    println!(
        "ISSUE869_RUNTIME_EDITOR_EMITTERS_READBACK path={} cues={} first={} direction={:?}",
        package_path.display(),
        audio.cue_count,
        audio.cues[0].cue_id,
        audio.cues[0].direction
    );
}

fn package_value(
    share_id: &str,
    audio_path: &str,
) -> Result<serde_json::Value, litd_engine::EngineError> {
    let endpoint = RuntimePackageEndpoint {
        mode: RuntimePackageHostMode::Loopback,
        host: "127.0.0.1".to_string(),
        port: 8490,
        path: format!("/share/{share_id}"),
    };
    let assets = vec![RuntimePackageAssetRef {
        product_id: "litd.asset.issue849.spatial_wav".to_string(),
        source_relative_path: audio_path.to_string(),
        source_sha256: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            .to_string(),
        source_bytes: 220_544,
    }];
    let document_fingerprint = "0849ad0c0849ad0c";
    let play_build_fingerprint = "0849beef0849beef";
    let manifest_fingerprint = compute_runtime_manifest_fingerprint(
        share_id,
        "agent.issue849",
        LITD_RUNTIME_ID,
        &endpoint,
        document_fingerprint,
        play_build_fingerprint,
        &assets,
    )?;
    let host_uri = endpoint.uri();
    Ok(json!({
        "schema": LITD_QUICK_SHARE_SCHEMA,
        "share_id": share_id,
        "package_id": format!("litd.quick_share.{share_id}"),
        "created_by": "agent.issue849",
        "runtime_id": LITD_RUNTIME_ID,
        "lock_in_policy": LITD_LOCK_IN_POLICY,
        "endpoint": endpoint,
        "host_uri": host_uri,
        "document": {
            "schema": "litd.lowered_document.v1",
            "document_id": "calyx://world/issue849-runtime-audio",
            "runtime_audio": {
                "listener": {
                    "position": [0.0, 0.0, 0.0],
                    "orientation_xyzw": [0.0, 0.0, 0.0, 1.0],
                    "velocity": [0.0, 0.0, 0.0]
                },
                "cues": [
                    cue("trg_gate_open", "snd_gate_open", "positional_sound", [4.0, 0.0, -2.0], [0.0, 0.0, 0.0], "sfx", 0.0),
                    cue("trg_music_start", "snd_low_music", "music", [0.0, 0.0, -10.0], [0.0, 0.0, 0.0], "music", 0.0),
                    cue("trg_forest_ambience", "snd_forest_ambience", "ambience", [-8.0, 0.0, 3.0], [0.0, 0.0, 0.0], "sfx", 0.25)
                ]
            }
        },
        "document_fingerprint": document_fingerprint,
        "play_build_fingerprint": play_build_fingerprint,
        "asset_count": assets.len(),
        "assets": assets,
        "manifest_fingerprint": manifest_fingerprint
    }))
}

fn editor_emitter_package_value(
    share_id: &str,
    audio_path: &str,
) -> Result<serde_json::Value, litd_engine::EngineError> {
    let endpoint = RuntimePackageEndpoint {
        mode: RuntimePackageHostMode::Loopback,
        host: "127.0.0.1".to_string(),
        port: 8690,
        path: format!("/share/{share_id}"),
    };
    let assets = vec![RuntimePackageAssetRef {
        product_id: "litd.asset.issue869.audio.chime".to_string(),
        source_relative_path: audio_path.to_string(),
        source_sha256: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
            .to_string(),
        source_bytes: 220_544,
    }];
    let document = json!({
        "schema": "litd.lowered_document.v1",
        "calyx_document_id": "calyx://world/issue869-runtime-audio",
        "revision_id": "rev-issue869-runtime-audio",
        "objects": {
            "world": {
                "id": "world",
                "kind": "WorldRoot",
                "parent": null,
                "transform": transform([0.0, 0.0, 0.0]),
                "properties": {}
            },
            "audio.crypt_gate": emitter(EmitterArgs {
        object_id: "audio.crypt_gate",
        trigger_id: "trg_crypt_gate",
        cue_id: "snd_crypt_gate",
        kind: "positional_sound",
        bus: "sfx",
        position: [4.0, 0.0, -2.0],
        velocity: [0.0, 0.0, -6.0],
        occlusion: 0.2,
    }),
            "audio.low_score": emitter(EmitterArgs {
        object_id: "audio.low_score",
        trigger_id: "trg_score",
        cue_id: "snd_score",
        kind: "music",
        bus: "music",
        position: [0.0, 0.0, -12.0],
        velocity: [0.0, 0.0, 0.0],
        occlusion: 0.0,
    }),
            "audio.damp_cavern": emitter(EmitterArgs {
        object_id: "audio.damp_cavern",
        trigger_id: "trg_cavern",
        cue_id: "snd_cavern",
        kind: "ambience",
        bus: "sfx",
        position: [-7.0, 0.0, 3.0],
        velocity: [0.0, 0.0, 0.0],
        occlusion: 0.35,
    })
        }
    });
    let document_fingerprint = "0869ad0c0869ad0c";
    let play_build_fingerprint = "0869beef0869beef";
    let manifest_fingerprint = compute_runtime_manifest_fingerprint(
        share_id,
        "agent.issue869",
        LITD_RUNTIME_ID,
        &endpoint,
        document_fingerprint,
        play_build_fingerprint,
        &assets,
    )?;
    let host_uri = endpoint.uri();
    Ok(json!({
        "schema": LITD_QUICK_SHARE_SCHEMA,
        "share_id": share_id,
        "package_id": format!("litd.quick_share.{share_id}"),
        "created_by": "agent.issue869",
        "runtime_id": LITD_RUNTIME_ID,
        "lock_in_policy": LITD_LOCK_IN_POLICY,
        "endpoint": endpoint,
        "host_uri": host_uri,
        "document": document,
        "document_fingerprint": document_fingerprint,
        "play_build_fingerprint": play_build_fingerprint,
        "asset_count": assets.len(),
        "assets": assets,
        "manifest_fingerprint": manifest_fingerprint
    }))
}

fn cue(
    trigger_id: &str,
    cue_id: &str,
    kind: &str,
    position: [f32; 3],
    velocity: [f32; 3],
    bus: &str,
    occlusion: f32,
) -> serde_json::Value {
    json!({
        "trigger_id": trigger_id,
        "cue_id": cue_id,
        "kind": kind,
        "asset_product_id": "litd.asset.issue849.spatial_wav",
        "bus": bus,
        "position": position,
        "velocity": velocity,
        "min_distance_meters": 1.0,
        "max_distance_meters": 32.0,
        "spatialization_strength": 0.85,
        "volume_db": -9.0,
        "playback_rate": 1.0,
        "occlusion": { "factor": occlusion },
        "reverb_zone": {
            "zone_id": "forest_edge",
            "center": [0.0, 0.0, 0.0],
            "radius_meters": 20.0,
            "wet_mix": 0.35,
            "feedback": 0.55,
            "damping": 0.25
        }
    })
}

struct EmitterArgs<'a> {
    object_id: &'a str,
    trigger_id: &'a str,
    cue_id: &'a str,
    kind: &'a str,
    bus: &'a str,
    position: [f32; 3],
    velocity: [f32; 3],
    occlusion: f32,
}

fn emitter(args: EmitterArgs<'_>) -> serde_json::Value {
    let EmitterArgs {
        object_id,
        trigger_id,
        cue_id,
        kind,
        bus,
        position,
        velocity,
        occlusion,
    } = args;
    json!({
        "id": object_id,
        "kind": "SoundEmitter",
        "parent": "world",
        "transform": transform(position),
        "properties": {
            "audio.product_id": "litd.asset.issue869.audio.chime",
            "audio.trigger_id": trigger_id,
            "audio.cue_id": cue_id,
            "audio.kind": kind,
            "audio.bus": bus,
            "audio.velocity": format!("{},{},{}", velocity[0], velocity[1], velocity[2]),
            "audio.direction": "0,0,-1",
            "audio.cone_inner_degrees": "90",
            "audio.cone_outer_degrees": "180",
            "audio.min_distance_meters": "1",
            "audio.max_distance_meters": "32",
            "audio.spatialization_strength": "0.85",
            "audio.volume_db": "-9",
            "audio.playback_rate": "1",
            "audio.occlusion_factor": occlusion.to_string()
        }
    })
}

fn transform(translation: [f32; 3]) -> serde_json::Value {
    json!({
        "translation": translation,
        "rotation": [0.0, 0.0, 0.0, 1.0],
        "scale": [1.0, 1.0, 1.0]
    })
}

fn test_root(label: &str) -> PathBuf {
    Path::new("target").join("test-data").join(format!(
        "issue849-runtime-audio-{label}-{}",
        std::process::id()
    ))
}
