use std::{collections::BTreeMap, path::Path};

use calyx_assay::DEFAULT_GATE_PANEL_LENSES;
use calyx_core::{Modality, Slot, SlotShape, SlotState};
use calyx_registry::{
    CapabilitySignalKind, FastembedBgem3Lens, FastembedSparseLens, Lens, LensRuntime, LensSpec,
    OnnxColbertFileSpec, OnnxColbertLens, OnnxFileSpec, OnnxLens, OnnxProviderPolicy, Registry,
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
        if !cpu_explicit_text_candidate(slot) {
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
        // The CPU-explicit content panel is a derived runtime view. A source
        // slot parked for the default GPU/no-fallback runtime may be admitted
        // here only after the explicit CPU lens actually loads.
        if register_cpu_explicit_text_lens(&mut registry, snapshot)? {
            slot.state = SlotState::Active;
            loaded_learned += 1;
        } else {
            slot.state = SlotState::Parked;
        }
    }

    if loaded_learned < DEFAULT_GATE_PANEL_LENSES {
        return Err(measurement_failed(
            "load_cpu_explicit_panel",
            format!(
                "content ingest requires at least {DEFAULT_GATE_PANEL_LENSES} CPU-explicit text learned-encoder lenses; panel v{} loaded {loaded_learned}",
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

fn register_cpu_explicit_text_lens(
    registry: &mut Registry,
    snapshot: &RegistryLensSnapshot,
) -> Result<bool, EngineCalyxContentError> {
    let Some(spec) = &snapshot.spec else {
        return Ok(false);
    };
    let Some(runtime) = cpu_explicit_text_runtime(spec) else {
        return Ok(false);
    };
    match runtime {
        CpuExplicitTextRuntime::DenseOnnx => {
            register_cpu_explicit_dense_onnx_lens(registry, snapshot, spec)?
        }
        CpuExplicitTextRuntime::FastembedSparse => {
            register_cpu_explicit_fastembed_sparse_lens(registry, snapshot, spec)?
        }
        CpuExplicitTextRuntime::FastembedBgem3 => {
            register_cpu_explicit_fastembed_bgem3_lens(registry, snapshot, spec)?
        }
        CpuExplicitTextRuntime::OnnxColbert => {
            register_cpu_explicit_onnx_colbert_lens(registry, snapshot, spec)?
        }
    }
    Ok(true)
}

fn register_cpu_explicit_dense_onnx_lens(
    registry: &mut Registry,
    snapshot: &RegistryLensSnapshot,
    spec: &LensSpec,
) -> Result<(), EngineCalyxContentError> {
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
    register_cpu_explicit_loaded_lens(registry, snapshot, spec, lens, "ONNX dense")
}

fn register_cpu_explicit_fastembed_sparse_lens(
    registry: &mut Registry,
    snapshot: &RegistryLensSnapshot,
    spec: &LensSpec,
) -> Result<(), EngineCalyxContentError> {
    let lens =
        FastembedSparseLens::from_lens_spec_with_policy(spec, OnnxProviderPolicy::CpuExplicit)
            .map_err(|error| {
                measurement_failed(
                    "load_cpu_explicit_lens",
                    format!(
                        "load CPU-explicit fastembed sparse lens {} failed: {}: {}",
                        spec.name, error.code, error.message
                    ),
                )
            })?;
    register_cpu_explicit_loaded_lens(registry, snapshot, spec, lens, "fastembed sparse")
}

fn register_cpu_explicit_fastembed_bgem3_lens(
    registry: &mut Registry,
    snapshot: &RegistryLensSnapshot,
    spec: &LensSpec,
) -> Result<(), EngineCalyxContentError> {
    let lens =
        FastembedBgem3Lens::from_lens_spec_with_policy(spec, OnnxProviderPolicy::CpuExplicit)
            .map_err(|error| {
                measurement_failed(
                    "load_cpu_explicit_lens",
                    format!(
                        "load CPU-explicit fastembed BGE-M3 lens {} failed: {}: {}",
                        spec.name, error.code, error.message
                    ),
                )
            })?;
    register_cpu_explicit_loaded_lens(registry, snapshot, spec, lens, "fastembed BGE-M3")
}

fn register_cpu_explicit_onnx_colbert_lens(
    registry: &mut Registry,
    snapshot: &RegistryLensSnapshot,
    spec: &LensSpec,
) -> Result<(), EngineCalyxContentError> {
    let file_spec = OnnxColbertFileSpec::from_lens_spec(spec)
        .map_err(|error| {
            measurement_failed(
                "load_cpu_explicit_lens",
                format!(
                    "prepare CPU-explicit ONNX ColBERT lens {} failed: {}: {}",
                    spec.name, error.code, error.message
                ),
            )
        })?
        .with_provider_policy(OnnxProviderPolicy::CpuExplicit);
    let lens = OnnxColbertLens::from_files(file_spec).map_err(|error| {
        measurement_failed(
            "load_cpu_explicit_lens",
            format!(
                "load CPU-explicit ONNX ColBERT lens {} failed: {}: {}",
                spec.name, error.code, error.message
            ),
        )
    })?;
    register_cpu_explicit_loaded_lens(registry, snapshot, spec, lens, "ONNX ColBERT")
}

fn register_cpu_explicit_loaded_lens<L>(
    registry: &mut Registry,
    snapshot: &RegistryLensSnapshot,
    spec: &LensSpec,
    lens: L,
    runtime_label: &str,
) -> Result<(), EngineCalyxContentError>
where
    L: Lens + 'static,
{
    registry
        .register_frozen_with_spec(lens, snapshot.contract.clone(), spec.clone())
        .map_err(|error| {
            measurement_failed(
                "load_cpu_explicit_lens",
                format!(
                    "register CPU-explicit {runtime_label} lens {} failed: {}: {}",
                    spec.name, error.code, error.message
                ),
            )
        })?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CpuExplicitTextRuntime {
    DenseOnnx,
    FastembedSparse,
    FastembedBgem3,
    OnnxColbert,
}

fn cpu_explicit_text_runtime(spec: &LensSpec) -> Option<CpuExplicitTextRuntime> {
    match (&spec.output, &spec.runtime) {
        (SlotShape::Dense(_), LensRuntime::Onnx { .. }) => Some(CpuExplicitTextRuntime::DenseOnnx),
        (SlotShape::Sparse(_), LensRuntime::FastembedSparse { .. }) => {
            Some(CpuExplicitTextRuntime::FastembedSparse)
        }
        (
            SlotShape::Dense(_) | SlotShape::Sparse(_) | SlotShape::Multi { .. },
            LensRuntime::FastembedBgem3 { .. },
        ) => Some(CpuExplicitTextRuntime::FastembedBgem3),
        (SlotShape::Multi { .. }, LensRuntime::OnnxColbert { .. }) => {
            Some(CpuExplicitTextRuntime::OnnxColbert)
        }
        _ => None,
    }
}

fn cpu_explicit_text_candidate(slot: &Slot) -> bool {
    matches!(slot.state, SlotState::Active | SlotState::Parked)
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use calyx_core::{Asymmetry, LensId, Placement, QuantPolicy, SlotId, SlotKey, SlotResource};
    use calyx_registry::{FastembedBgem3Output, NormPolicy};

    use super::*;

    #[test]
    fn cpu_explicit_text_runtime_accepts_sparse_and_colbert_a37_families() {
        assert_eq!(
            cpu_explicit_text_runtime(&spec(
                SlotShape::Dense(768),
                LensRuntime::Onnx {
                    model_id: "dense".to_string(),
                    files: files()
                }
            )),
            Some(CpuExplicitTextRuntime::DenseOnnx)
        );
        assert_eq!(
            cpu_explicit_text_runtime(&spec(
                SlotShape::Sparse(30_522),
                LensRuntime::FastembedSparse {
                    model_id: "splade_pp_en_v1".to_string(),
                    files: files()
                }
            )),
            Some(CpuExplicitTextRuntime::FastembedSparse)
        );
        assert_eq!(
            cpu_explicit_text_runtime(&spec(
                SlotShape::Multi { token_dim: 384 },
                LensRuntime::OnnxColbert {
                    model_id: "answerai-colbert-small-v1".to_string(),
                    files: files()
                }
            )),
            Some(CpuExplicitTextRuntime::OnnxColbert)
        );
        assert_eq!(
            cpu_explicit_text_runtime(&spec(
                SlotShape::Multi { token_dim: 1024 },
                LensRuntime::FastembedBgem3 {
                    model_id: "bge-m3".to_string(),
                    files: files(),
                    output: FastembedBgem3Output::Colbert
                }
            )),
            Some(CpuExplicitTextRuntime::FastembedBgem3)
        );
    }

    #[test]
    fn cpu_explicit_text_runtime_rejects_shape_runtime_mismatches() {
        assert_eq!(
            cpu_explicit_text_runtime(&spec(
                SlotShape::Sparse(30_522),
                LensRuntime::Onnx {
                    model_id: "dense".to_string(),
                    files: files()
                }
            )),
            None
        );
        assert_eq!(
            cpu_explicit_text_runtime(&spec(
                SlotShape::Dense(384),
                LensRuntime::OnnxColbert {
                    model_id: "answerai-colbert-small-v1".to_string(),
                    files: files()
                }
            )),
            None
        );
    }

    #[test]
    fn cpu_explicit_text_candidate_accepts_active_and_parked_text_slots_only() {
        assert!(cpu_explicit_text_candidate(&slot(
            SlotState::Active,
            Modality::Text,
            false,
            false
        )));
        assert!(cpu_explicit_text_candidate(&slot(
            SlotState::Parked,
            Modality::Text,
            false,
            false
        )));
        assert!(!cpu_explicit_text_candidate(&slot(
            SlotState::Retired,
            Modality::Text,
            false,
            false
        )));
        assert!(!cpu_explicit_text_candidate(&slot(
            SlotState::Active,
            Modality::Image,
            false,
            false
        )));
        assert!(!cpu_explicit_text_candidate(&slot(
            SlotState::Active,
            Modality::Text,
            true,
            false
        )));
        assert!(!cpu_explicit_text_candidate(&slot(
            SlotState::Active,
            Modality::Text,
            false,
            true
        )));
    }

    fn spec(output: SlotShape, runtime: LensRuntime) -> LensSpec {
        LensSpec {
            name: "unit-lens".to_string(),
            runtime,
            output,
            modality: Modality::Text,
            weights_sha256: [1; 32],
            corpus_hash: [2; 32],
            norm_policy: NormPolicy::Finite,
            max_batch: None,
            axis: None,
            asymmetry: Asymmetry::None,
            quant_default: QuantPolicy::turboquant_default(),
            truncate_dim: None,
            recall_delta: 0.02,
            retrieval_only: false,
            excluded_from_dedup: false,
        }
    }

    fn files() -> Vec<PathBuf> {
        vec![
            PathBuf::from("model.onnx"),
            PathBuf::from("tokenizer.json"),
            PathBuf::from("config.json"),
        ]
    }

    fn slot(
        state: SlotState,
        modality: Modality,
        retrieval_only: bool,
        excluded_from_dedup: bool,
    ) -> Slot {
        let slot_id = SlotId::new(7);
        Slot {
            slot_id,
            slot_key: SlotKey::new(slot_id, "unit-text"),
            lens_id: LensId::from_bytes([7; 16]),
            shape: SlotShape::Dense(768),
            modality,
            asymmetry: Asymmetry::None,
            quant: QuantPolicy::None,
            resource: SlotResource {
                cost: Default::default(),
                placement: Placement::Cpu,
            },
            axis: None,
            retrieval_only,
            excluded_from_dedup,
            bits_about: Default::default(),
            state,
            added_at_panel_version: 1,
        }
    }
}
