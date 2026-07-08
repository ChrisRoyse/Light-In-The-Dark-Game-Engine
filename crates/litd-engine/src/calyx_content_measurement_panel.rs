use std::{collections::BTreeMap, path::Path};

use calyx_assay::DEFAULT_GATE_PANEL_LENSES;
use calyx_core::{Modality, Slot, SlotShape, SlotState};
use calyx_registry::{
    CapabilitySignalKind, LensRuntime, OnnxFileSpec, OnnxLens, OnnxProviderPolicy, Registry,
    RegistryLensSnapshot, VaultPanelState, load_vault_panel_state, signal_kind_from_spec,
};

use crate::calyx_content::EngineCalyxContentError;

pub(crate) fn load_cpu_explicit_panel_state(
    vault_dir: &Path,
) -> Result<VaultPanelState, EngineCalyxContentError> {
    let source = load_vault_panel_state(vault_dir).map_err(|error| {
        measurement_failed(
            "load_panel",
            format!(
                "load measurement panel {} failed: {}: {}",
                vault_dir.display(),
                error.code,
                error.message
            ),
        )
    })?;
    let snapshot = source.registry_snapshot.clone().ok_or_else(|| {
        measurement_failed(
            "load_panel",
            format!(
                "measurement panel {} has no manifest-backed registry snapshot",
                vault_dir.display()
            ),
        )
    })?;
    let snapshots = snapshot
        .lenses
        .iter()
        .map(|lens| (lens.lens_id, lens))
        .collect::<BTreeMap<_, _>>();
    let mut panel = source.panel.clone();
    let mut registry = Registry::new();
    let mut loaded_learned = 0usize;

    for slot in &mut panel.slots {
        if !content_text_slot(slot) {
            continue;
        }
        let snapshot = snapshots.get(&slot.lens_id).ok_or_else(|| {
            measurement_failed(
                "load_cpu_explicit_panel",
                format!(
                    "active text slot {} lens {} has no registry snapshot",
                    slot.slot_key.key(),
                    slot.lens_id
                ),
            )
        })?;
        let spec = snapshot.spec.as_ref().ok_or_else(|| {
            measurement_failed(
                "load_cpu_explicit_panel",
                format!(
                    "active text slot {} lens {} has no structured lens spec",
                    slot.slot_key.key(),
                    slot.lens_id
                ),
            )
        })?;
        if signal_kind_from_spec(spec) != CapabilitySignalKind::LearnedEncoder {
            slot.state = SlotState::Parked;
            continue;
        }
        if register_cpu_explicit_dense_onnx_lens(&mut registry, snapshot)? {
            loaded_learned += 1;
        } else {
            slot.state = SlotState::Parked;
        }
    }

    if loaded_learned < DEFAULT_GATE_PANEL_LENSES {
        return Err(measurement_failed(
            "load_cpu_explicit_panel",
            format!(
                "content ingest requires at least {DEFAULT_GATE_PANEL_LENSES} CPU-explicit dense ONNX text learned-encoder lenses; panel v{} loaded {loaded_learned}",
                panel.version
            ),
        ));
    }

    Ok(VaultPanelState {
        panel,
        registry,
        registry_snapshot: Some(snapshot),
    })
}

fn register_cpu_explicit_dense_onnx_lens(
    registry: &mut Registry,
    snapshot: &RegistryLensSnapshot,
) -> Result<bool, EngineCalyxContentError> {
    let Some(spec) = &snapshot.spec else {
        return Ok(false);
    };
    if !matches!(spec.output, SlotShape::Dense(_)) {
        return Ok(false);
    }
    let LensRuntime::Onnx { .. } = &spec.runtime else {
        return Ok(false);
    };
    let file_spec = OnnxFileSpec::from_lens_spec(spec)
        .map_err(|error| {
            measurement_failed(
                "load_cpu_explicit_lens",
                format!(
                    "prepare CPU-explicit ONNX lens {} failed: {}: {}",
                    spec.name, error.code, error.message
                ),
            )
        })?
        .with_provider_policy(OnnxProviderPolicy::CpuExplicit);
    let lens = OnnxLens::from_files(file_spec).map_err(|error| {
        measurement_failed(
            "load_cpu_explicit_lens",
            format!(
                "load CPU-explicit ONNX lens {} failed: {}: {}",
                spec.name, error.code, error.message
            ),
        )
    })?;
    registry
        .register_frozen_with_spec(lens, snapshot.contract.clone(), spec.clone())
        .map_err(|error| {
            measurement_failed(
                "load_cpu_explicit_lens",
                format!(
                    "register CPU-explicit ONNX lens {} failed: {}: {}",
                    spec.name, error.code, error.message
                ),
            )
        })?;
    Ok(true)
}

fn content_text_slot(slot: &Slot) -> bool {
    slot.state == SlotState::Active
        && slot.modality == Modality::Text
        && !slot.retrieval_only
        && !slot.excluded_from_dedup
}

fn measurement_failed(
    phase: impl Into<String>,
    reason: impl Into<String>,
) -> EngineCalyxContentError {
    EngineCalyxContentError::Measurement {
        phase: phase.into(),
        reason: reason.into(),
    }
}
