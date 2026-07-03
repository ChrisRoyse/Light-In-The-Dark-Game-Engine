use std::{
    f32::consts::PI,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    game_package::{
        LITD_LOCK_IN_POLICY, LITD_QUICK_SHARE_SCHEMA, LITD_RUNTIME_ID, RuntimePackageAssetRef,
        RuntimePackageEndpoint, RuntimePackageHostMode, compute_runtime_manifest_fingerprint,
    },
};
use serde_json::json;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue849_game_positional_audio")?;
    let assets = run.run_dir().join("assets/audio");
    fs::create_dir_all(&assets)?;
    let wav_path = assets.join("issue849_spatial.wav");
    write_test_wav(&wav_path, 261.63, 2_200)?;
    let package_path = run.run_dir().join("issue849-audio.litdgame.json");
    let state_path = run.run_dir().join("runtime-state.json");
    let report_path = run.run_dir().join("manual-fsv-report.json");
    fs::write(
        &package_path,
        serde_json::to_vec_pretty(&package_value("issue849audio", &wav_path)?)?,
    )?;

    let output = Command::new(litd_game_bin())
        .arg("--package")
        .arg(&package_path)
        .arg("--runtime-state")
        .arg(&state_path)
        .arg("--max-frames")
        .arg("3")
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "litd-game failed: status={:?} stdout={} stderr={}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let state_bytes = fs::read(&state_path)?;
    let state: serde_json::Value = serde_json::from_slice(&state_bytes)?;
    let audio = state
        .get("audio")
        .ok_or("runtime state did not contain audio")?;
    let report = json!({
        "schema_version": 1,
        "issue": 849,
        "source_of_truth": {
            "package_path": package_path,
            "runtime_state_path": state_path,
            "wav_path": wav_path,
            "litd_game_stdout": String::from_utf8_lossy(&output.stdout),
        },
        "observed_audio": audio,
        "assertions": {
            "triggered_count": audio["triggered_count"],
            "cue_count": audio["cue_count"],
            "spatial_snapshot_present": audio["spatial_snapshot"].is_object(),
            "presentation_state_only": true
        }
    });
    let bytes = serde_json::to_vec_pretty(&report)?;
    fs::write(&report_path, &bytes)?;
    let readback: serde_json::Value = serde_json::from_slice(&fs::read(&report_path)?)?;
    if readback != report {
        return Err("report readback mismatch".into());
    }
    println!(
        "ISSUE849_GAME_AUDIO_FSV report={} bytes={} sha256={} state={} wav={} stdout={}",
        report_path.display(),
        bytes.len(),
        litd_hash::sha256_hex(&bytes),
        state_path.display(),
        wav_path.display(),
        String::from_utf8_lossy(&output.stdout).trim()
    );
    Ok(())
}

fn litd_game_bin() -> PathBuf {
    let mut path = std::env::current_exe().expect("current executable path");
    path.pop();
    if path.file_name().and_then(|name| name.to_str()) == Some("examples") {
        path.pop();
    }
    path.join(format!("litd-game{}", std::env::consts::EXE_SUFFIX))
}

fn package_value(
    share_id: &str,
    wav_path: &Path,
) -> Result<serde_json::Value, litd_engine::EngineError> {
    let endpoint = RuntimePackageEndpoint {
        mode: RuntimePackageHostMode::Loopback,
        host: "127.0.0.1".to_string(),
        port: 8490,
        path: format!("/share/{share_id}"),
    };
    let assets = vec![RuntimePackageAssetRef {
        product_id: "litd.asset.issue849.spatial_wav".to_string(),
        source_relative_path: relative_to(wav_path, wav_path.ancestors().nth(3).unwrap()),
        source_sha256: file_sha256(wav_path),
        source_bytes: fs::metadata(wav_path).map(|meta| meta.len()).unwrap_or(0),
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
                    cue("trg_gate_open", "snd_gate_open", "positional_sound", [4.0, 0.0, -2.0], "sfx", 0.0),
                    cue("trg_music_start", "snd_low_music", "music", [0.0, 0.0, -10.0], "music", 0.0),
                    cue("trg_forest_ambience", "snd_forest_ambience", "ambience", [-8.0, 0.0, 3.0], "sfx", 0.25)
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

fn cue(
    trigger_id: &str,
    cue_id: &str,
    kind: &str,
    position: [f32; 3],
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
        "velocity": [0.0, 0.0, 0.0],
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

fn relative_to(path: &Path, root: &Path) -> String {
    path.strip_prefix(root).unwrap().display().to_string()
}

fn file_sha256(path: &Path) -> String {
    litd_hash::sha256_hex(&fs::read(path).expect("read wav for sha256"))
}

fn write_test_wav(path: &Path, frequency_hz: f32, duration_ms: u32) -> hound::Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 44_100,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec)?;
    let frame_count = spec.sample_rate * duration_ms / 1000;
    for frame in 0..frame_count {
        let t = frame as f32 / spec.sample_rate as f32;
        let sample = (t * frequency_hz * 2.0 * PI).sin() * 0.2;
        writer.write_sample((sample * i16::MAX as f32) as i16)?;
    }
    writer.finalize()
}
