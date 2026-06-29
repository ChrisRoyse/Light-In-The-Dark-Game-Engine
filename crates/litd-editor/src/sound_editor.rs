//! Sound editor authoring records, imports, trigger bindings, and preview transport.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use litd_engine::EngineError;

use crate::{
    asset_vault::AssetVaultRecord,
    history::{stable_fingerprint, to_stable_ron},
};

const SCHEMA_VERSION: u32 = 1;
const SOURCE_ISSUE: u32 = 1277;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundEditorRecord {
    pub schema_version: u32,
    pub source_issue: u32,
    pub library: Vec<SoundLibraryEntry>,
    pub named_sounds: Vec<NamedSoundVariable>,
    pub trigger_bindings: Vec<TriggerSoundBinding>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundLibraryEntry {
    pub asset_id: String,
    pub category: SoundCategory,
    pub file_name: String,
    pub source_path: String,
    pub sha256: String,
    pub length_ms: u64,
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    pub bytes_on_disk: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SoundCategory {
    Abilities,
    Buildings,
    Doodads,
    Units,
    Ambient,
    Dialogue,
    Interface,
    Imported,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamedSoundVariable {
    pub variable_name: String,
    pub asset_id: String,
    pub playback: SoundPlaybackParams,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundPlaybackParams {
    pub volume: f32,
    pub pitch: f32,
    pub channel: SoundChannel,
    pub spatial: SoundSpatialMode,
    pub looping: bool,
    pub fade_in_ms: u32,
    pub fade_out_ms: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SoundChannel {
    Effects,
    Music,
    Ambient,
    Dialogue,
    Interface,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SoundSpatialMode {
    TwoD,
    ThreeD {
        position: [f32; 3],
        min_distance_m: f32,
        max_distance_m: f32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerSoundBinding {
    pub trigger_id: String,
    pub action_id: String,
    pub variable_name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundEditorRuntime {
    pub library_rows: Vec<SoundLibraryRow>,
    pub resolved_trigger_bindings: Vec<ResolvedTriggerSound>,
    pub preview: Option<PreviewTransportState>,
    pub source_fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundLibraryRow {
    pub category: SoundCategory,
    pub file_name: String,
    pub variable_names: Vec<String>,
    pub length_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedTriggerSound {
    pub trigger_id: String,
    pub action_id: String,
    pub variable_name: String,
    pub asset_id: String,
    pub file_name: String,
    pub length_ms: u64,
    pub playback: SoundPlaybackParams,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewTransportState {
    pub variable_name: String,
    pub state: PreviewPlaybackState,
    pub cursor_ms: u64,
    pub length_ms: u64,
    pub playback: SoundPlaybackParams,
    pub source_asset_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PreviewPlaybackState {
    Playing,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WavMetadata {
    length_ms: u64,
    sample_rate_hz: u32,
    channels: u16,
    bits_per_sample: u16,
    data_bytes: u32,
}

impl SoundEditorRecord {
    pub fn new(
        library: Vec<SoundLibraryEntry>,
        named_sounds: Vec<NamedSoundVariable>,
        trigger_bindings: Vec<TriggerSoundBinding>,
    ) -> Result<Self, EngineError> {
        let record = Self {
            schema_version: SCHEMA_VERSION,
            source_issue: SOURCE_ISSUE,
            library,
            named_sounds,
            trigger_bindings,
        };
        record.validate()?;
        Ok(record)
    }

    pub fn validate(&self) -> Result<(), EngineError> {
        if self.schema_version != SCHEMA_VERSION || self.source_issue != SOURCE_ISSUE {
            return invalid_sound_editor("schema", "unexpected sound editor record identity");
        }
        let mut assets = BTreeMap::new();
        let mut paths = BTreeSet::new();
        for entry in &self.library {
            entry.validate()?;
            if assets.insert(entry.asset_id.as_str(), entry).is_some() {
                return invalid_sound_editor(
                    "library.asset_id",
                    format!("duplicate asset {}", entry.asset_id),
                );
            }
            if !paths.insert(entry.source_path.as_str()) {
                return invalid_sound_editor(
                    "library.source_path",
                    format!("duplicate sound path {}", entry.source_path),
                );
            }
        }
        let mut named = BTreeSet::new();
        for sound in &self.named_sounds {
            sound.validate()?;
            if !assets.contains_key(sound.asset_id.as_str()) {
                return invalid_sound_editor(
                    "named_sounds.asset_id",
                    format!(
                        "sound variable {} references missing asset {}",
                        sound.variable_name, sound.asset_id
                    ),
                );
            }
            if !named.insert(sound.variable_name.as_str()) {
                return invalid_sound_editor(
                    "named_sounds.variable_name",
                    format!("duplicate sound variable {}", sound.variable_name),
                );
            }
        }
        for binding in &self.trigger_bindings {
            binding.validate()?;
            if !named.contains(binding.variable_name.as_str()) {
                return invalid_sound_editor(
                    "trigger_bindings.variable_name",
                    format!(
                        "trigger {} action {} references missing sound variable {}",
                        binding.trigger_id, binding.action_id, binding.variable_name
                    ),
                );
            }
        }
        Ok(())
    }

    pub fn stable_fingerprint(&self) -> Result<String, EngineError> {
        self.validate()?;
        stable_fingerprint(self)
    }
}

impl SoundLibraryEntry {
    pub fn validate(&self) -> Result<(), EngineError> {
        validate_symbol("library.asset_id", &self.asset_id)?;
        if self.file_name.trim().is_empty() || self.source_path.trim().is_empty() {
            return invalid_sound_editor("library.path", "file name and source path are required");
        }
        if !is_sha256_hex(&self.sha256) {
            return invalid_sound_editor("library.sha256", "must be 64 lowercase hex chars");
        }
        if self.length_ms == 0
            || self.sample_rate_hz == 0
            || self.channels == 0
            || self.bits_per_sample == 0
            || self.bytes_on_disk == 0
        {
            return invalid_sound_editor(
                "library.metadata",
                "decoded length, sample rate, channels, bit depth, and bytes are required",
            );
        }
        Ok(())
    }
}

impl NamedSoundVariable {
    pub fn validate(&self) -> Result<(), EngineError> {
        validate_symbol("named_sounds.variable_name", &self.variable_name)?;
        validate_symbol("named_sounds.asset_id", &self.asset_id)?;
        self.playback.validate()
    }
}

impl SoundPlaybackParams {
    pub fn validate(&self) -> Result<(), EngineError> {
        if !self.volume.is_finite() || !(0.0..=1.0).contains(&self.volume) {
            return invalid_sound_editor("playback.volume", "volume must be finite in 0.0..=1.0");
        }
        if !self.pitch.is_finite() || !(0.125..=4.0).contains(&self.pitch) {
            return invalid_sound_editor("playback.pitch", "pitch must be finite in 0.125..=4.0");
        }
        if self.fade_in_ms > 60_000 || self.fade_out_ms > 60_000 {
            return invalid_sound_editor("playback.fade", "fade durations must be <= 60000 ms");
        }
        self.spatial.validate()
    }
}

impl SoundSpatialMode {
    fn validate(&self) -> Result<(), EngineError> {
        match self {
            SoundSpatialMode::TwoD => Ok(()),
            SoundSpatialMode::ThreeD {
                position,
                min_distance_m,
                max_distance_m,
            } => {
                if position.iter().any(|value| !value.is_finite()) {
                    return invalid_sound_editor(
                        "playback.spatial.position",
                        "3D sound position must be finite",
                    );
                }
                if !min_distance_m.is_finite()
                    || !max_distance_m.is_finite()
                    || *min_distance_m <= 0.0
                    || *max_distance_m < *min_distance_m
                {
                    return invalid_sound_editor(
                        "playback.spatial.distance",
                        "3D sound distances must be finite and ordered",
                    );
                }
                Ok(())
            }
        }
    }
}

impl TriggerSoundBinding {
    pub fn validate(&self) -> Result<(), EngineError> {
        validate_symbol("trigger_bindings.trigger_id", &self.trigger_id)?;
        validate_symbol("trigger_bindings.action_id", &self.action_id)?;
        validate_symbol("trigger_bindings.variable_name", &self.variable_name)
    }
}

pub fn import_sound_file(
    path: &Path,
    category: SoundCategory,
    asset_id: impl Into<String>,
) -> Result<SoundLibraryEntry, EngineError> {
    let asset_id = asset_id.into();
    validate_symbol("import.asset_id", &asset_id)?;
    if extension(path) != Some("wav".to_string()) {
        return invalid_sound_editor("import.extension", "sound editor imports require WAV");
    }
    let bytes = fs::read(path).map_err(|error| io_sound_error("import.read", path, error))?;
    let metadata = parse_wav_metadata(&bytes)?;
    let file_name = path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.sound_editor.import.file_name".to_string(),
            reason: format!("invalid file name {}", path.display()),
        })?
        .to_string();
    let entry = SoundLibraryEntry {
        asset_id,
        category,
        file_name,
        source_path: path.display().to_string(),
        sha256: sha256_hex(&bytes),
        length_ms: metadata.length_ms,
        sample_rate_hz: metadata.sample_rate_hz,
        channels: metadata.channels,
        bits_per_sample: metadata.bits_per_sample,
        bytes_on_disk: bytes.len() as u64,
    };
    entry.validate()?;
    Ok(entry)
}

pub fn sound_library_entry_from_vault_record(
    record: &AssetVaultRecord,
    category: SoundCategory,
) -> Result<SoundLibraryEntry, EngineError> {
    let entry = import_sound_file(&record.absolute_path, category, record.file_stem())?;
    if entry.sha256 != record.sha256 || entry.bytes_on_disk != record.bytes_on_disk {
        return invalid_sound_editor(
            "vault.provenance",
            format!("vault metadata mismatch for {}", record.relative_path),
        );
    }
    Ok(SoundLibraryEntry {
        source_path: record.relative_path.clone(),
        ..entry
    })
}

pub fn save_sound_editor_record(
    path: &Path,
    record: &SoundEditorRecord,
) -> Result<(), EngineError> {
    record.validate()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| io_sound_error("save.parent", parent, error))?;
    }
    fs::write(path, to_stable_ron(record)?).map_err(|error| io_sound_error("save", path, error))
}

pub fn load_sound_editor_record(path: &Path) -> Result<SoundEditorRecord, EngineError> {
    let text = fs::read_to_string(path).map_err(|error| io_sound_error("load", path, error))?;
    let record: SoundEditorRecord =
        ron::from_str(&text).map_err(|error| EngineError::SerializationFailed {
            format: "ron",
            reason: error.to_string(),
        })?;
    record.validate()?;
    Ok(record)
}

pub fn build_sound_editor_runtime(
    record: &SoundEditorRecord,
    preview_variable_name: Option<&str>,
    preview_cursor_ms: u64,
) -> Result<SoundEditorRuntime, EngineError> {
    record.validate()?;
    let assets = record
        .library
        .iter()
        .map(|entry| (entry.asset_id.as_str(), entry))
        .collect::<BTreeMap<_, _>>();
    let named = record
        .named_sounds
        .iter()
        .map(|sound| (sound.variable_name.as_str(), sound))
        .collect::<BTreeMap<_, _>>();
    let mut variable_by_asset = BTreeMap::<&str, Vec<String>>::new();
    for sound in &record.named_sounds {
        variable_by_asset
            .entry(sound.asset_id.as_str())
            .or_default()
            .push(sound.variable_name.clone());
    }
    let library_rows = record
        .library
        .iter()
        .map(|entry| SoundLibraryRow {
            category: entry.category,
            file_name: entry.file_name.clone(),
            variable_names: variable_by_asset
                .get(entry.asset_id.as_str())
                .cloned()
                .unwrap_or_default(),
            length_ms: entry.length_ms,
        })
        .collect();
    let mut resolved_trigger_bindings = Vec::new();
    for binding in &record.trigger_bindings {
        resolved_trigger_bindings.push(resolve_trigger_sound(record, binding)?);
    }
    let preview = match preview_variable_name {
        Some(variable_name) => {
            let sound =
                named
                    .get(variable_name)
                    .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                        field: "editor.sound_editor.preview.variable_name".to_string(),
                        reason: format!("missing preview sound variable {variable_name}"),
                    })?;
            let entry = assets.get(sound.asset_id.as_str()).ok_or_else(|| {
                EngineError::UiRenderInvalidConfig {
                    field: "editor.sound_editor.preview.asset_id".to_string(),
                    reason: format!("missing preview asset {}", sound.asset_id),
                }
            })?;
            if preview_cursor_ms > entry.length_ms {
                return invalid_sound_editor(
                    "preview.cursor_ms",
                    format!(
                        "cursor {preview_cursor_ms} exceeds sound length {}",
                        entry.length_ms
                    ),
                );
            }
            Some(PreviewTransportState {
                variable_name: sound.variable_name.clone(),
                state: PreviewPlaybackState::Playing,
                cursor_ms: preview_cursor_ms,
                length_ms: entry.length_ms,
                playback: sound.playback.clone(),
                source_asset_id: entry.asset_id.clone(),
            })
        }
        None => None,
    };
    Ok(SoundEditorRuntime {
        library_rows,
        resolved_trigger_bindings,
        preview,
        source_fingerprint: record.stable_fingerprint()?,
    })
}

pub fn stop_preview(
    record: &SoundEditorRecord,
    variable_name: &str,
) -> Result<PreviewTransportState, EngineError> {
    let runtime = build_sound_editor_runtime(record, Some(variable_name), 0)?;
    let mut preview = runtime
        .preview
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.sound_editor.preview".to_string(),
            reason: "preview state was not produced".to_string(),
        })?;
    preview.state = PreviewPlaybackState::Stopped;
    Ok(preview)
}

fn resolve_trigger_sound(
    record: &SoundEditorRecord,
    binding: &TriggerSoundBinding,
) -> Result<ResolvedTriggerSound, EngineError> {
    let sound = record
        .named_sounds
        .iter()
        .find(|sound| sound.variable_name == binding.variable_name)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.sound_editor.trigger_bindings.variable_name".to_string(),
            reason: format!("missing sound variable {}", binding.variable_name),
        })?;
    let entry = record
        .library
        .iter()
        .find(|entry| entry.asset_id == sound.asset_id)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.sound_editor.trigger_bindings.asset_id".to_string(),
            reason: format!("missing sound asset {}", sound.asset_id),
        })?;
    Ok(ResolvedTriggerSound {
        trigger_id: binding.trigger_id.clone(),
        action_id: binding.action_id.clone(),
        variable_name: sound.variable_name.clone(),
        asset_id: entry.asset_id.clone(),
        file_name: entry.file_name.clone(),
        length_ms: entry.length_ms,
        playback: sound.playback.clone(),
    })
}

fn parse_wav_metadata(bytes: &[u8]) -> Result<WavMetadata, EngineError> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return invalid_sound_editor("wav.header", "expected RIFF/WAVE header");
    }
    let declared = read_u32_le(bytes, 4)? as usize + 8;
    if declared > bytes.len() {
        return invalid_sound_editor("wav.size", "RIFF size exceeds file length");
    }
    let mut offset = 12usize;
    let mut fmt = None;
    let mut data_bytes = None;
    while offset + 8 <= declared {
        let chunk_id = &bytes[offset..offset + 4];
        let chunk_len = read_u32_le(bytes, offset + 4)? as usize;
        let data_start = offset + 8;
        let data_end = data_start.checked_add(chunk_len).ok_or_else(|| {
            EngineError::UiRenderInvalidConfig {
                field: "editor.sound_editor.wav.chunk".to_string(),
                reason: "chunk length overflow".to_string(),
            }
        })?;
        if data_end > bytes.len() || data_end > declared {
            return invalid_sound_editor("wav.chunk", "chunk exceeds RIFF bounds");
        }
        match chunk_id {
            b"fmt " => fmt = Some(parse_wav_fmt(&bytes[data_start..data_end])?),
            b"data" => data_bytes = Some(chunk_len as u32),
            _ => {}
        }
        offset = data_end + (chunk_len % 2);
    }
    let (sample_rate_hz, channels, bits_per_sample, byte_rate, block_align) =
        fmt.ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.sound_editor.wav.fmt".to_string(),
            reason: "missing fmt chunk".to_string(),
        })?;
    let data_bytes = data_bytes.ok_or_else(|| EngineError::UiRenderInvalidConfig {
        field: "editor.sound_editor.wav.data".to_string(),
        reason: "missing data chunk".to_string(),
    })?;
    if data_bytes == 0 || data_bytes % u32::from(block_align) != 0 {
        return invalid_sound_editor("wav.data", "data chunk must contain whole samples");
    }
    let length_ms = ((u128::from(data_bytes) * 1000) / u128::from(byte_rate)) as u64;
    if length_ms == 0 {
        return invalid_sound_editor("wav.length", "decoded length must be non-zero");
    }
    Ok(WavMetadata {
        length_ms,
        sample_rate_hz,
        channels,
        bits_per_sample,
        data_bytes,
    })
}

fn parse_wav_fmt(bytes: &[u8]) -> Result<(u32, u16, u16, u32, u16), EngineError> {
    if bytes.len() < 16 {
        return invalid_sound_editor("wav.fmt", "fmt chunk is too short");
    }
    let audio_format = read_u16_le(bytes, 0)?;
    if audio_format != 1 {
        return invalid_sound_editor("wav.fmt.format", "only PCM WAV is supported");
    }
    let channels = read_u16_le(bytes, 2)?;
    let sample_rate_hz = read_u32_le(bytes, 4)?;
    let byte_rate = read_u32_le(bytes, 8)?;
    let block_align = read_u16_le(bytes, 12)?;
    let bits_per_sample = read_u16_le(bytes, 14)?;
    if channels == 0 || sample_rate_hz == 0 || byte_rate == 0 || block_align == 0 {
        return invalid_sound_editor("wav.fmt.zero", "WAV format values must be non-zero");
    }
    if bits_per_sample == 0 || bits_per_sample % 8 != 0 {
        return invalid_sound_editor("wav.fmt.bits", "bits per sample must be byte-aligned");
    }
    let expected_block_align = channels.checked_mul(bits_per_sample / 8).ok_or_else(|| {
        EngineError::UiRenderInvalidConfig {
            field: "editor.sound_editor.wav.fmt.block_align".to_string(),
            reason: "block align overflow".to_string(),
        }
    })?;
    if block_align != expected_block_align {
        return invalid_sound_editor("wav.fmt.block_align", "block align mismatch");
    }
    let expected_byte_rate = sample_rate_hz
        .checked_mul(u32::from(block_align))
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.sound_editor.wav.fmt.byte_rate".to_string(),
            reason: "byte rate overflow".to_string(),
        })?;
    if byte_rate != expected_byte_rate {
        return invalid_sound_editor("wav.fmt.byte_rate", "byte rate mismatch");
    }
    Ok((
        sample_rate_hz,
        channels,
        bits_per_sample,
        byte_rate,
        block_align,
    ))
}

fn read_u16_le(bytes: &[u8], offset: usize) -> Result<u16, EngineError> {
    let value =
        bytes
            .get(offset..offset + 2)
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.sound_editor.wav.read_u16".to_string(),
                reason: "unexpected end of WAV data".to_string(),
            })?;
    Ok(u16::from_le_bytes([value[0], value[1]]))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Result<u32, EngineError> {
    let value =
        bytes
            .get(offset..offset + 4)
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.sound_editor.wav.read_u32".to_string(),
                reason: "unexpected end of WAV data".to_string(),
            })?;
    Ok(u32::from_le_bytes([value[0], value[1], value[2], value[3]]))
}

fn validate_symbol(field: &str, value: &str) -> Result<(), EngineError> {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return invalid_sound_editor(field, "symbol cannot be empty");
    };
    if !(first.is_ascii_alphabetic() || first == '_')
        || !chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    {
        return invalid_sound_editor(field, format!("{value:?} must be an ASCII identifier"));
    }
    Ok(())
}

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn io_sound_error(field: &str, path: &Path, error: std::io::Error) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.sound_editor.{field}"),
        reason: format!("{}: {error}", path.display()),
    }
}

fn invalid_sound_editor<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(EngineError::UiRenderInvalidConfig {
        field: format!("editor.sound_editor.{}", field.into()),
        reason: reason.into(),
    })
}

#[cfg(test)]
#[path = "sound_editor_tests.rs"]
mod tests;
