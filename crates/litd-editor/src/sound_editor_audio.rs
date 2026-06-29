use litd_engine::EngineError;

use super::{SoundAudioCodec, invalid_sound_editor};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AudioMetadata {
    pub codec: SoundAudioCodec,
    pub length_ms: u64,
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub bits_per_sample: Option<u16>,
}

pub(super) fn parse_audio_metadata(
    extension: &str,
    bytes: &[u8],
) -> Result<AudioMetadata, EngineError> {
    match extension {
        "wav" => parse_wav_metadata(bytes),
        "ogg" => parse_ogg_vorbis_metadata(bytes),
        other => invalid_sound_editor(
            "import.extension",
            format!("unsupported sound editor import extension {other:?}"),
        ),
    }
}

fn parse_wav_metadata(bytes: &[u8]) -> Result<AudioMetadata, EngineError> {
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
        let data_end = checked_end(data_start, chunk_len, "wav.chunk")?;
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
    Ok(AudioMetadata {
        codec: SoundAudioCodec::PcmWav,
        length_ms,
        sample_rate_hz,
        channels,
        bits_per_sample: Some(bits_per_sample),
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

fn parse_ogg_vorbis_metadata(bytes: &[u8]) -> Result<AudioMetadata, EngineError> {
    let mut offset = 0usize;
    let mut channels = None;
    let mut sample_rate_hz = None;
    let mut final_granule = None;
    while offset + 27 <= bytes.len() {
        if &bytes[offset..offset + 4] != b"OggS" {
            return invalid_sound_editor("ogg.page", "expected OggS page capture pattern");
        }
        let granule = read_u64_le(bytes, offset + 6)?;
        let segment_count = usize::from(bytes[offset + 26]);
        let segment_table_start = offset + 27;
        let segment_table_end =
            checked_end(segment_table_start, segment_count, "ogg.segment_table")?;
        if segment_table_end > bytes.len() {
            return invalid_sound_editor("ogg.segment_table", "segment table exceeds file");
        }
        let body_len = bytes[segment_table_start..segment_table_end]
            .iter()
            .map(|byte| usize::from(*byte))
            .sum::<usize>();
        let body_start = segment_table_end;
        let body_end = checked_end(body_start, body_len, "ogg.body")?;
        if body_end > bytes.len() {
            return invalid_sound_editor("ogg.body", "page body exceeds file");
        }
        let body = &bytes[body_start..body_end];
        if body.len() >= 30 && body[0] == 1 && &body[1..7] == b"vorbis" {
            channels = Some(u16::from(body[11]));
            sample_rate_hz = Some(read_u32_le(body, 12)?);
        }
        if granule != u64::MAX {
            final_granule = Some(granule);
        }
        offset = body_end;
    }
    if offset != bytes.len() {
        return invalid_sound_editor("ogg.trailing", "trailing partial Ogg page");
    }
    let channels = channels.ok_or_else(|| EngineError::UiRenderInvalidConfig {
        field: "editor.sound_editor.ogg.identification".to_string(),
        reason: "missing Vorbis identification packet".to_string(),
    })?;
    let sample_rate_hz = sample_rate_hz.ok_or_else(|| EngineError::UiRenderInvalidConfig {
        field: "editor.sound_editor.ogg.sample_rate".to_string(),
        reason: "missing Vorbis sample rate".to_string(),
    })?;
    if channels == 0 || sample_rate_hz == 0 {
        return invalid_sound_editor(
            "ogg.identification",
            "channels and sample rate must be non-zero",
        );
    }
    let final_granule = final_granule.ok_or_else(|| EngineError::UiRenderInvalidConfig {
        field: "editor.sound_editor.ogg.granule".to_string(),
        reason: "missing final granule position".to_string(),
    })?;
    let length_ms = ((u128::from(final_granule) * 1000) / u128::from(sample_rate_hz)) as u64;
    if length_ms == 0 {
        return invalid_sound_editor("ogg.length", "decoded length must be non-zero");
    }
    Ok(AudioMetadata {
        codec: SoundAudioCodec::OggVorbis,
        length_ms,
        sample_rate_hz,
        channels,
        bits_per_sample: None,
    })
}

fn checked_end(start: usize, len: usize, field: &str) -> Result<usize, EngineError> {
    start
        .checked_add(len)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: format!("editor.sound_editor.{field}"),
            reason: "chunk length overflow".to_string(),
        })
}

fn read_u16_le(bytes: &[u8], offset: usize) -> Result<u16, EngineError> {
    let value =
        bytes
            .get(offset..offset + 2)
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.sound_editor.read_u16".to_string(),
                reason: "unexpected end of audio data".to_string(),
            })?;
    Ok(u16::from_le_bytes([value[0], value[1]]))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Result<u32, EngineError> {
    let value =
        bytes
            .get(offset..offset + 4)
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.sound_editor.read_u32".to_string(),
                reason: "unexpected end of audio data".to_string(),
            })?;
    Ok(u32::from_le_bytes([value[0], value[1], value[2], value[3]]))
}

fn read_u64_le(bytes: &[u8], offset: usize) -> Result<u64, EngineError> {
    let value =
        bytes
            .get(offset..offset + 8)
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.sound_editor.read_u64".to_string(),
                reason: "unexpected end of audio data".to_string(),
            })?;
    Ok(u64::from_le_bytes([
        value[0], value[1], value[2], value[3], value[4], value[5], value[6], value[7],
    ]))
}
