use std::collections::BTreeSet;
use std::time::Instant;

use calyx_core::{CalyxError, Input, Modality, Slot, SlotState, SlotVector};
use calyx_registry::LensRuntime;

use super::super::SavedTemplatePanelBuild;
use super::errors::{runtime_detail, warm_cli_error, warm_error};
use super::progress::{probe_ok_record, probe_progress_record};
use super::{WarmProbeReport, WarmProgressLog};
use crate::error::{CliError, CliResult};
use crate::lens_commands::support::{
    runtime_name, slot_norm, slot_prefix, validate_vector_contract,
};

pub(super) fn probe_panel(
    build: &SavedTemplatePanelBuild,
    progress_log: Option<&WarmProgressLog>,
    template: &str,
) -> CliResult<Vec<WarmProbeReport>> {
    let mut seen = BTreeSet::new();
    let mut reports = Vec::new();
    let slots = content_slots(build).collect::<Vec<_>>();
    let total = slots
        .iter()
        .map(|slot| slot.lens_id)
        .collect::<BTreeSet<_>>()
        .len();
    let mut ordinal = 0;
    for slot in slots {
        if !seen.insert(slot.lens_id) {
            continue;
        }
        ordinal += 1;
        let spec = build.registry.lens_spec(slot.lens_id).ok_or_else(|| {
            CliError::from(CalyxError::registry_unavailable(format!(
                "warm probe slot={} key={} lens={} has no LensSpec in registry",
                slot.slot_id.get(),
                slot.slot_key.key(),
                slot.lens_id
            )))
        })?;
        if let Some(log) = progress_log {
            log.append(&probe_progress_record(
                template,
                "probe_start",
                ordinal,
                total,
                slot,
                spec.name.as_str(),
                &spec.runtime,
                None,
                None,
            ))?;
        }
        let input = Input::new(slot.modality, probe_bytes(slot.modality)?);
        let started = Instant::now();
        let vector = match build.registry.measure(slot.lens_id, &input) {
            Ok(vector) => vector,
            Err(error) => {
                if let Some(log) = progress_log {
                    log.append(&probe_progress_record(
                        template,
                        "probe_error",
                        ordinal,
                        total,
                        slot,
                        spec.name.as_str(),
                        &spec.runtime,
                        Some(started.elapsed().as_millis()),
                        Some((error.code, error.message.as_str())),
                    ))?;
                }
                return Err(warm_error(slot, spec.name.as_str(), &spec.runtime, error));
            }
        };
        if let Err(error) = validate_vector_contract(&vector, slot.shape, spec.norm_policy) {
            if let Some(log) = progress_log {
                log.append(&probe_progress_record(
                    template,
                    "probe_error",
                    ordinal,
                    total,
                    slot,
                    spec.name.as_str(),
                    &spec.runtime,
                    Some(started.elapsed().as_millis()),
                    Some((error.code(), error.message())),
                ))?;
            }
            return Err(warm_cli_error(
                slot,
                spec.name.as_str(),
                &spec.runtime,
                error,
            ));
        }
        let report = report_probe(
            slot,
            spec.name.as_str(),
            &spec.runtime,
            &vector,
            started.elapsed().as_millis(),
        );
        if let Some(log) = progress_log {
            log.append(&probe_ok_record(
                template,
                ordinal,
                total,
                slot,
                spec.name.as_str(),
                &spec.runtime,
                &report,
            ))?;
        }
        reports.push(report);
    }
    Ok(reports)
}

fn report_probe(
    slot: &Slot,
    spec_name: &str,
    runtime: &LensRuntime,
    vector: &SlotVector,
    elapsed_ms: u128,
) -> WarmProbeReport {
    let (vector_kind, vector_len) = vector_kind_len(vector);
    WarmProbeReport {
        slot: slot.slot_id.get(),
        key: slot.slot_key.key().to_string(),
        lens_id: slot.lens_id.to_string(),
        spec_name: spec_name.to_string(),
        runtime: runtime_name(runtime),
        runtime_detail: runtime_detail(runtime),
        modality: slot.modality,
        shape: slot.shape,
        placement: slot.resource.placement,
        vector_kind,
        vector_len,
        norm: slot_norm(vector),
        first_values: slot_prefix(vector, 4),
        elapsed_ms,
    }
}
pub(super) fn content_slots(build: &SavedTemplatePanelBuild) -> impl Iterator<Item = &Slot> {
    build.panel.slots.iter().filter(|slot| {
        slot.state == SlotState::Active && !slot.retrieval_only && !slot.excluded_from_dedup
    })
}

pub(super) fn vector_kind_len(vector: &SlotVector) -> (&'static str, usize) {
    match vector {
        SlotVector::Dense { data, .. } => ("dense", data.len()),
        SlotVector::Sparse { entries, .. } => ("sparse", entries.len()),
        SlotVector::Multi { tokens, .. } => ("multi", tokens.len()),
        SlotVector::Absent { .. } => ("absent", 0),
    }
}

pub(super) fn probe_bytes(modality: Modality) -> CliResult<Vec<u8>> {
    match modality {
        Modality::Text => Ok(b"Calyx Blackwell warm-load probe: semantic text path.".to_vec()),
        Modality::Code => Ok(b"fn calyx_warm_probe() -> u32 { 42 }".to_vec()),
        Modality::Image => Ok(one_pixel_png().to_vec()),
        Modality::Audio => Ok(warm_audio_wav()),
        Modality::Video => Ok(b"RIFF\x24\x00\x00\x00AVI LIST calyx warm probe".to_vec()),
        Modality::Protein => Ok(b"MKTFFVLLL".to_vec()),
        Modality::Dna => Ok(b"ACGTNACGTN".to_vec()),
        Modality::Molecule => Ok(b"CCO".to_vec()),
        Modality::Structured => Ok(br#"{"calyx_warm_probe":true,"value":42}"#.to_vec()),
        Modality::Mixed => Ok(b"Calyx mixed modality warm probe with text and metadata.".to_vec()),
    }
}
fn one_pixel_png() -> &'static [u8] {
    &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x08, 0xd7, 0x63, 0xf8,
        0xcf, 0xc0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xdd, 0x8d, 0xb0, 0x00, 0x00, 0x00,
        0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ]
}

fn warm_audio_wav() -> Vec<u8> {
    const SAMPLE_RATE: u32 = 16_000;
    const SAMPLES: u32 = SAMPLE_RATE;
    const CHANNELS: u16 = 1;
    const BITS_PER_SAMPLE: u16 = 16;
    const BYTES_PER_SAMPLE: u16 = BITS_PER_SAMPLE / 8;
    const DATA_BYTES: u32 = SAMPLES * BYTES_PER_SAMPLE as u32;

    let mut wav = Vec::with_capacity(44 + DATA_BYTES as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + DATA_BYTES).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&CHANNELS.to_le_bytes());
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * CHANNELS as u32 * BYTES_PER_SAMPLE as u32).to_le_bytes());
    wav.extend_from_slice(&(CHANNELS * BYTES_PER_SAMPLE).to_le_bytes());
    wav.extend_from_slice(&BITS_PER_SAMPLE.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&DATA_BYTES.to_le_bytes());
    for index in 0..SAMPLES {
        let phase = index as f32 * 2.0 * std::f32::consts::PI * 440.0 / SAMPLE_RATE as f32;
        let sample = (phase.sin() * 0.25 * i16::MAX as f32) as i16;
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}
