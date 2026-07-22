use std::{collections::BTreeMap, path::Path};

use calyx_assay::DEFAULT_GATE_PANEL_LENSES;
use calyx_core::{
    CalyxError, Input, LensId, Modality, Result as CalyxResult, Slot, SlotShape, SlotState,
    SlotVector,
};
use calyx_registry::{
    CandleDevicePolicy, CandleLens, CapabilitySignalKind, FastembedBgem3Lens, FastembedQwen3Lens,
    FastembedSparseLens, Lens, LensRuntime, LensSpec, OnnxColbertFileSpec, OnnxColbertLens,
    OnnxFileSpec, OnnxLens, OnnxProviderPolicy, Registry, RegistryLensSnapshot, StaticLookupLens,
    VaultPanelState, load_vault_panel_state, signal_kind_from_spec,
};

use crate::calyx_content::EngineCalyxContentError;

/// How many learned-encoder text lenses actually loaded vs addon-pending stubs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CpuExplicitPanelLoadStats {
    pub loaded_learned: usize,
    pub pending_learned: usize,
}

pub(crate) fn load_cpu_explicit_panel_state(
    vault_dir: &Path,
) -> Result<VaultPanelState, EngineCalyxContentError> {
    let (state, _stats) = load_cpu_explicit_panel_state_with_stats(vault_dir)?;
    Ok(state)
}

pub(crate) fn load_cpu_explicit_panel_state_with_stats(
    vault_dir: &Path,
) -> Result<(VaultPanelState, CpuExplicitPanelLoadStats), EngineCalyxContentError> {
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
    let mut pending_learned = 0usize;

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
        //
        // Multi-embedder mandate (#1348 / #1479 / #1775): a learned-encoder text
        // family present in the source panel but not surfaceable by the CPU-explicit
        // content panel must FAIL LOUD -- never silently parked/omitted from the
        // derived A37 roster. Every LOCALLY-runnable learned text family loads through
        // its explicit CPU runtime below: dense-ONNX, fastembed-sparse, BGE-M3,
        // ONNX-ColBERT, fastembed-qwen3 + candle-local (candle CPU) and static-lookup
        // (mmap CPU). The families that stay fail-loud here are non-local or non-
        // content-embedding: tei-http (remote endpoint), multimodal-adapter (external
        // cross-modal subprocess bridge, no in-process CPU device policy) and
        // fastembed-reranker (cross-encoder Dense(1) score, not a content vector).
        // external-cmd is Unknown (not learned) and is parked above before here.
        let Some(runtime) = cpu_explicit_text_runtime(spec) else {
            return Err(measurement_failed(
                "load_cpu_explicit_panel",
                format!(
                    "learned-encoder text slot {} lens {} family (output {:?}, runtime {}) has no CPU-explicit content-panel surfacing; the multi-embedder mandate forbids silently excluding an available A37 family",
                    slot.slot_key.key(),
                    slot.lens_id,
                    spec.output,
                    lens_runtime_label(&spec.runtime),
                ),
            ));
        };
        match register_cpu_explicit_text_lens(&mut registry, snapshot, spec, runtime) {
            Ok(()) => {
                slot.state = SlotState::Active;
                loaded_learned += 1;
            }
            Err(error) if is_lens_unreachable(&error) => {
                // The AI addon (ONNX runtime) is unavailable for THIS lens. Rather
                // than fail the whole authoring persist (#1791), register a pending
                // stub carrying the exact frozen contract + spec so the declared-
                // lens gate and the A37 roster identity still hold, and the measure
                // path degrades this slot to absent(LensUnavailable) for addon-time
                // backfill. Mirrors calyx-mcp ingest:385 degradation semantics.
                register_pending_unavailable_lens(&mut registry, snapshot, spec)?;
                slot.state = SlotState::Active;
                pending_learned += 1;
            }
            Err(error) => return Err(error),
        }
    }

    let declared_learned = loaded_learned + pending_learned;
    if declared_learned < DEFAULT_GATE_PANEL_LENSES {
        return Err(measurement_failed(
            "load_cpu_explicit_panel",
            format!(
                "content ingest requires a panel that DECLARES at least {DEFAULT_GATE_PANEL_LENSES} CPU-explicit text learned-encoder lenses; panel v{} declares {declared_learned} ({loaded_learned} loaded, {pending_learned} pending addon)",
                panel.version
            ),
        ));
    }

    Ok((
        VaultPanelState {
            panel,
            registry,
            registry_snapshot: Some(snapshot),
        },
        CpuExplicitPanelLoadStats {
            loaded_learned,
            pending_learned,
        },
    ))
}

fn register_cpu_explicit_text_lens(
    registry: &mut Registry,
    snapshot: &RegistryLensSnapshot,
    spec: &LensSpec,
    runtime: CpuExplicitTextRuntime,
) -> Result<(), EngineCalyxContentError> {
    match runtime {
        CpuExplicitTextRuntime::DenseOnnx => {
            register_cpu_explicit_dense_onnx_lens(registry, snapshot, spec)
        }
        CpuExplicitTextRuntime::FastembedSparse => {
            register_cpu_explicit_fastembed_sparse_lens(registry, snapshot, spec)
        }
        CpuExplicitTextRuntime::FastembedBgem3 => {
            register_cpu_explicit_fastembed_bgem3_lens(registry, snapshot, spec)
        }
        CpuExplicitTextRuntime::OnnxColbert => {
            register_cpu_explicit_onnx_colbert_lens(registry, snapshot, spec)
        }
        CpuExplicitTextRuntime::FastembedQwen3 => {
            register_cpu_explicit_fastembed_qwen3_lens(registry, snapshot, spec)
        }
        CpuExplicitTextRuntime::CandleLocal => {
            register_cpu_explicit_candle_local_lens(registry, snapshot, spec)
        }
        CpuExplicitTextRuntime::StaticLookup => {
            register_cpu_explicit_static_lookup_lens(registry, snapshot, spec)
        }
    }
}

/// Stable short label for a persisted lens runtime, used only for structured
/// fail-loud diagnostics when a learned text family cannot be surfaced.
fn lens_runtime_label(runtime: &LensRuntime) -> &'static str {
    match runtime {
        LensRuntime::Algorithmic { .. } => "algorithmic",
        LensRuntime::TeiHttp { .. } => "tei_http",
        LensRuntime::CandleLocal { .. } => "candle_local",
        LensRuntime::Onnx { .. } => "onnx",
        LensRuntime::OnnxColbert { .. } => "onnx_colbert",
        LensRuntime::FastembedSparse { .. } => "fastembed_sparse",
        LensRuntime::FastembedBgem3 { .. } => "fastembed_bgem3",
        LensRuntime::FastembedReranker { .. } => "fastembed_reranker",
        LensRuntime::FastembedQwen3 { .. } => "fastembed_qwen3",
        LensRuntime::StaticLookup { .. } => "static_lookup",
        LensRuntime::MultimodalAdapter { .. } => "multimodal_adapter",
        LensRuntime::ExternalCmd { .. } => "external_cmd",
    }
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

fn register_cpu_explicit_fastembed_qwen3_lens(
    registry: &mut Registry,
    snapshot: &RegistryLensSnapshot,
    spec: &LensSpec,
) -> Result<(), EngineCalyxContentError> {
    let lens =
        FastembedQwen3Lens::from_lens_spec_with_policy(spec, CandleDevicePolicy::CpuExplicit)
            .map_err(|error| {
                measurement_failed(
                    "load_cpu_explicit_lens",
                    format!(
                        "load CPU-explicit fastembed qwen3 lens {} failed: {}: {}",
                        spec.name, error.code, error.message
                    ),
                )
            })?;
    register_cpu_explicit_loaded_lens(registry, snapshot, spec, lens, "fastembed qwen3")
}

fn register_cpu_explicit_candle_local_lens(
    registry: &mut Registry,
    snapshot: &RegistryLensSnapshot,
    spec: &LensSpec,
) -> Result<(), EngineCalyxContentError> {
    let lens = CandleLens::from_lens_spec_with_policy(spec, CandleDevicePolicy::CpuExplicit)
        .map_err(|error| {
            measurement_failed(
                "load_cpu_explicit_lens",
                format!(
                    "load CPU-explicit candle-local lens {} failed: {}: {}",
                    spec.name, error.code, error.message
                ),
            )
        })?;
    register_cpu_explicit_loaded_lens(registry, snapshot, spec, lens, "candle-local")
}

fn register_cpu_explicit_static_lookup_lens(
    registry: &mut Registry,
    snapshot: &RegistryLensSnapshot,
    spec: &LensSpec,
) -> Result<(), EngineCalyxContentError> {
    let lens = StaticLookupLens::from_lens_spec(spec).map_err(|error| {
        measurement_failed(
            "load_cpu_explicit_lens",
            format!(
                "load CPU-explicit static-lookup lens {} failed: {}: {}",
                spec.name, error.code, error.message
            ),
        )
    })?;
    register_cpu_explicit_loaded_lens(registry, snapshot, spec, lens, "static-lookup")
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
    FastembedQwen3,
    CandleLocal,
    StaticLookup,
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
        // #1775: the remaining locally-runnable learned text families. qwen3 and
        // candle-local are dense candle encoders run on an explicit CPU device
        // policy; static-lookup is a dense mmap embedding table (CPU by nature).
        (SlotShape::Dense(_), LensRuntime::FastembedQwen3 { .. }) => {
            Some(CpuExplicitTextRuntime::FastembedQwen3)
        }
        (SlotShape::Dense(_), LensRuntime::CandleLocal { .. }) => {
            Some(CpuExplicitTextRuntime::CandleLocal)
        }
        (SlotShape::Dense(_), LensRuntime::StaticLookup { .. }) => {
            Some(CpuExplicitTextRuntime::StaticLookup)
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

/// True when a lens-load failure is the addon-absent signature (ORT unreachable
/// or missing on-disk weights/embeddings), not a genuine corruption/regression.
/// The load helpers embed `error.code` in the reason string (#1791/#1890).
fn is_lens_unreachable(error: &EngineCalyxContentError) -> bool {
    match error {
        EngineCalyxContentError::Measurement { reason, .. } => {
            if reason.contains("CALYX_LENS_UNREACHABLE") {
                return true;
            }
            // Static-lookup / ONNX config points at files the AI addon never
            // installed: treat as pending_measurement, not hard authoring fail.
            let missing_asset = reason.contains("is not a file")
                || reason.contains("not found")
                || reason.contains("No such file")
                || reason.contains("os error 2")
                || reason.contains("The system cannot find");
            reason.contains("CALYX_LENS_CONFIG_INVALID") && missing_asset
        }
        _ => false,
    }
}

/// A declared-but-unavailable learned lens. It occupies the panel slot (so the
/// declared-lens gate and A37 roster identity are unchanged) yet always reports
/// `CALYX_LENS_UNREACHABLE` at measure time, which the content measure path
/// degrades to `absent(LensUnavailable)` and records as `pending_measurement`
/// for addon-time backfill (#1791).
#[derive(Clone)]
struct PendingUnavailableLens {
    id: LensId,
    shape: SlotShape,
    modality: Modality,
}

impl Lens for PendingUnavailableLens {
    fn id(&self) -> LensId {
        self.id
    }

    fn shape(&self) -> SlotShape {
        self.shape
    }

    fn modality(&self) -> Modality {
        self.modality
    }

    fn measure(&self, _input: &Input) -> CalyxResult<SlotVector> {
        Err(CalyxError::lens_unreachable(format!(
            "learned lens {} is unavailable (AI addon absent); measurement deferred for backfill",
            self.id
        )))
    }
}

fn register_pending_unavailable_lens(
    registry: &mut Registry,
    snapshot: &RegistryLensSnapshot,
    spec: &LensSpec,
) -> Result<(), EngineCalyxContentError> {
    let lens = PendingUnavailableLens {
        id: snapshot.contract.lens_id(),
        shape: snapshot.contract.shape(),
        modality: snapshot.contract.modality(),
    };
    registry
        .register_frozen_with_spec(lens, snapshot.contract.clone(), spec.clone())
        .map_err(|error| {
            measurement_failed(
                "load_cpu_explicit_lens",
                format!(
                    "register pending-unavailable lens {} failed: {}: {}",
                    spec.name, error.code, error.message
                ),
            )
        })?;
    Ok(())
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
#[path = "calyx_content_measurement_panel_tests.rs"]
mod tests;
