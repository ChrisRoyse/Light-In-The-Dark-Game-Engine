use litd_engine::fsv_artifacts::env_path;
use std::{fs, path::PathBuf};

use litd_editor::{
    history::{stable_fingerprint, to_stable_ron},
    sound_editor::{
        NamedSoundVariable, SoundCategory, SoundChannel, SoundEditorRecord, SoundPlaybackParams,
        SoundSpatialMode, TriggerSoundBinding, build_sound_editor_runtime, import_sound_file,
        load_sound_editor_record, save_sound_editor_record, stop_preview,
    },
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let root = env_path("LITD_EDITOR_SOUND_FSV_ROOT", "tmp/issue1277-sound-editor");
    let wav_path = root.join("imports").join("ashen_bell.wav");
    let record_path = root.join("sound_editor_record.ron");
    let runtime_path = root.join("sound_editor_runtime.ron");
    let stats_path = root.join("stats.txt");

    write_pcm_wav(&wav_path, 44_100, 1, 16, 4_410)?;
    let entry = import_sound_file(&wav_path, SoundCategory::Imported, "snd_ashen_bell_asset")?;
    let record = fixture_record(entry)?;
    let before_fingerprint = record.stable_fingerprint()?;
    save_sound_editor_record(&record_path, &record)?;
    let readback = load_sound_editor_record(&record_path)?;
    let readback_fingerprint = readback.stable_fingerprint()?;
    let runtime = build_sound_editor_runtime(&readback, Some("snd_ashen_bell"), 40)?;
    write_text(&runtime_path, &to_stable_ron(&runtime)?)?;
    let runtime_text = fs::read_to_string(&runtime_path)?;
    let runtime_fingerprint = stable_fingerprint(&runtime)?;
    let stopped = stop_preview(&readback, "snd_ashen_bell")?;

    let bell_binding = runtime
        .resolved_trigger_bindings
        .iter()
        .find(|binding| binding.variable_name == "snd_ashen_bell")
        .expect("fixture resolves bell binding");
    let spatial_binding = runtime
        .resolved_trigger_bindings
        .iter()
        .find(|binding| binding.variable_name == "snd_spatial_gate")
        .expect("fixture resolves spatial binding");
    let preview = runtime.preview.as_ref().expect("fixture starts preview");
    let wav_hash = file_sha256(&wav_path)?;

    write_text(
        &stats_path,
        &format!(
            "issue=1277\n\
             wav_file={}\n\
             wav_sha256={}\n\
             record_file={}\n\
             runtime_file={}\n\
             record_before_fingerprint={}\n\
             record_readback_fingerprint={}\n\
             record_readback_matches={}\n\
             library_count={}\n\
             named_sound_count={}\n\
             trigger_binding_count={}\n\
             decoded_length_ms={}\n\
             decoded_sample_rate_hz={}\n\
             decoded_channels={}\n\
             decoded_bits_per_sample={:?}\n\
             decoded_bytes_on_disk={}\n\
             library_row_file={}\n\
             library_row_variables={}\n\
             trigger_bell_resolution={}:{}:{}:{}:{}\n\
             trigger_spatial_resolution={}:{}:{}:{}:{}\n\
             preview_state={:?}\n\
             preview_cursor_ms={}\n\
             preview_length_ms={}\n\
             stop_preview_state={:?}\n\
             spatial_position={}\n\
             spatial_distance={}\n\
             runtime_readback_contains_bell_binding={}\n\
             runtime_readback_contains_preview={}\n\
             runtime_readback_contains_3d_position={}\n\
             runtime_readback_fingerprint={}\n",
            wav_path.display(),
            wav_hash,
            record_path.display(),
            runtime_path.display(),
            before_fingerprint,
            readback_fingerprint,
            before_fingerprint == readback_fingerprint,
            readback.library.len(),
            readback.named_sounds.len(),
            readback.trigger_bindings.len(),
            readback.library[0].length_ms,
            readback.library[0].sample_rate_hz,
            readback.library[0].channels,
            readback.library[0].bits_per_sample,
            readback.library[0].bytes_on_disk,
            runtime.library_rows[0].file_name,
            runtime.library_rows[0].variable_names.join("|"),
            bell_binding.trigger_id,
            bell_binding.action_id,
            bell_binding.variable_name,
            bell_binding.file_name,
            bell_binding.length_ms,
            spatial_binding.trigger_id,
            spatial_binding.action_id,
            spatial_binding.variable_name,
            spatial_binding.file_name,
            spatial_binding.length_ms,
            preview.state,
            preview.cursor_ms,
            preview.length_ms,
            stopped.state,
            spatial_position(spatial_binding),
            spatial_distance(spatial_binding),
            runtime_text.contains("variable_name: \"snd_ashen_bell\""),
            runtime_text.contains("state: Playing"),
            runtime_text.contains("position: (12.0, 3.5, -8.0)"),
            runtime_fingerprint,
        ),
    )?;
    println!("wrote sound editor FSV stats to {}", stats_path.display());
    Ok(())
}

fn fixture_record(
    entry: litd_editor::sound_editor::SoundLibraryEntry,
) -> Result<SoundEditorRecord, litd_engine::EngineError> {
    SoundEditorRecord::new(
        vec![entry],
        vec![
            NamedSoundVariable {
                variable_name: "snd_ashen_bell".to_string(),
                asset_id: "snd_ashen_bell_asset".to_string(),
                playback: SoundPlaybackParams {
                    volume: 0.75,
                    pitch: 1.0,
                    channel: SoundChannel::Effects,
                    spatial: SoundSpatialMode::TwoD,
                    looping: false,
                    fade_in_ms: 0,
                    fade_out_ms: 120,
                },
            },
            NamedSoundVariable {
                variable_name: "snd_spatial_gate".to_string(),
                asset_id: "snd_ashen_bell_asset".to_string(),
                playback: SoundPlaybackParams {
                    volume: 0.55,
                    pitch: 0.95,
                    channel: SoundChannel::Ambient,
                    spatial: SoundSpatialMode::ThreeD {
                        position: [12.0, 3.5, -8.0],
                        min_distance_m: 2.0,
                        max_distance_m: 48.0,
                    },
                    looping: true,
                    fade_in_ms: 250,
                    fade_out_ms: 500,
                },
            },
        ],
        vec![
            TriggerSoundBinding {
                trigger_id: "trg_intro".to_string(),
                action_id: "act_play_bell".to_string(),
                variable_name: "snd_ashen_bell".to_string(),
            },
            TriggerSoundBinding {
                trigger_id: "trg_ambush".to_string(),
                action_id: "act_play_spatial_gate".to_string(),
                variable_name: "snd_spatial_gate".to_string(),
            },
        ],
    )
}

fn spatial_position(binding: &litd_editor::sound_editor::ResolvedTriggerSound) -> String {
    match &binding.playback.spatial {
        SoundSpatialMode::ThreeD { position, .. } => {
            format!("{},{},{}", position[0], position[1], position[2])
        }
        SoundSpatialMode::TwoD => "2d".to_string(),
    }
}

fn spatial_distance(binding: &litd_editor::sound_editor::ResolvedTriggerSound) -> String {
    match &binding.playback.spatial {
        SoundSpatialMode::ThreeD {
            min_distance_m,
            max_distance_m,
            ..
        } => format!("{}..{}", min_distance_m, max_distance_m),
        SoundSpatialMode::TwoD => "2d".to_string(),
    }
}

fn file_sha256(path: &PathBuf) -> Result<String, Box<dyn std::error::Error>> {
    let bytes = fs::read(path)?;
    Ok(stable_hash_sha256(&bytes))
}

fn stable_hash_sha256(bytes: &[u8]) -> String {
    litd_hash::sha256_hex(bytes)
}

fn write_text(path: &PathBuf, text: &str) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text)?;
    Ok(())
}

fn write_pcm_wav(
    path: &PathBuf,
    sample_rate: u32,
    channels: u16,
    bits_per_sample: u16,
    sample_frames: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    let bytes_per_sample = u32::from(bits_per_sample / 8);
    let block_align = u32::from(channels) * bytes_per_sample;
    let data_bytes = sample_frames * block_align;
    let byte_rate = sample_rate * block_align;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&byte_rate.to_le_bytes());
    bytes.extend_from_slice(&(block_align as u16).to_le_bytes());
    bytes.extend_from_slice(&bits_per_sample.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_bytes.to_le_bytes());
    bytes.resize(bytes.len() + data_bytes as usize, 0);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, bytes)?;
    Ok(())
}
