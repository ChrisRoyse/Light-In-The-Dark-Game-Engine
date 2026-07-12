use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
};

use calyx_assay::{DEFAULT_GATE_PANEL_LENSES, a37_association_family};
use calyx_core::{
    AbsentReason, Anchor, AnchorKind, Constellation, CxFlags, CxId, Input, InputRef, LedgerRef,
    Modality, Slot, SlotId, SlotState, SlotVector, VaultId,
};
use calyx_registry::{
    CapabilitySignalKind, VaultPanelState, load_vault_panel_state, signal_kind_from_spec,
};

use crate::{
    calyx_content::{EngineCalyxContentError, EngineContentRecord},
    calyx_content_a37_identity::{EngineContentMeasurementReadback, measured_frozen_roster},
    calyx_content_measurement_panel::load_cpu_explicit_panel_state,
    calyx_paths::{ENGINE_CONTENT_PANEL_VAULT_NAME, resolve_engine_content_panel_vault},
    calyx_persistence::EngineCalyxDatabase,
};

pub const ENGINE_CALYX_CONTENT_MEASUREMENT_SCHEMA: &str =
    "litd.engine.calyx_content_measurement.v1";
pub const ENGINE_CONTENT_PANEL_TEMPLATE: &str = "constellation-24";
pub const ENGINE_CONTENT_MIN_ASSOCIATION_FAMILIES: usize = 2;

const ENGINE_CONTENT_CREATED_AT: u64 = 1_786_000_000;
const ENGINE_CONTENT_VAULT_SALT: &[u8] = b"litd-engine-content-constellation-issue1116";

#[derive(Clone)]
pub struct EngineContentMeasurementConfig {
    source: EngineContentMeasurementSource,
    min_learned_lenses: usize,
    min_association_families: usize,
}

#[derive(Clone)]
enum EngineContentMeasurementSource {
    CanonicalCpuExplicitVault,
    Vault(PathBuf),
    CpuExplicitVault(PathBuf),
    Preloaded {
        label: String,
        state: Arc<VaultPanelState>,
    },
}

impl fmt::Debug for EngineContentMeasurementConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EngineContentMeasurementConfig")
            .field("source", &self.source_label())
            .field("min_learned_lenses", &self.min_learned_lenses)
            .field("min_association_families", &self.min_association_families)
            .finish()
    }
}

impl EngineContentMeasurementConfig {
    pub fn default_panel_vault() -> Self {
        Self {
            source: EngineContentMeasurementSource::CanonicalCpuExplicitVault,
            min_learned_lenses: DEFAULT_GATE_PANEL_LENSES,
            min_association_families: ENGINE_CONTENT_MIN_ASSOCIATION_FAMILIES,
        }
    }

    pub fn from_panel_vault(vault_dir: impl Into<PathBuf>) -> Self {
        Self {
            source: EngineContentMeasurementSource::Vault(vault_dir.into()),
            min_learned_lenses: DEFAULT_GATE_PANEL_LENSES,
            min_association_families: ENGINE_CONTENT_MIN_ASSOCIATION_FAMILIES,
        }
    }

    pub fn from_cpu_explicit_panel_vault(vault_dir: impl Into<PathBuf>) -> Self {
        Self {
            source: EngineContentMeasurementSource::CpuExplicitVault(vault_dir.into()),
            min_learned_lenses: DEFAULT_GATE_PANEL_LENSES,
            min_association_families: ENGINE_CONTENT_MIN_ASSOCIATION_FAMILIES,
        }
    }

    pub fn from_loaded_panel_vault(
        vault_dir: impl Into<PathBuf>,
    ) -> Result<Self, EngineCalyxContentError> {
        let vault_dir = vault_dir.into();
        let state = load_vault_panel_state(&vault_dir).map_err(|error| {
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
        Ok(Self {
            source: EngineContentMeasurementSource::Preloaded {
                label: format!("vault:{}", normalized_path(&vault_dir)),
                state: Arc::new(state),
            },
            min_learned_lenses: DEFAULT_GATE_PANEL_LENSES,
            min_association_families: ENGINE_CONTENT_MIN_ASSOCIATION_FAMILIES,
        })
    }

    pub fn from_loaded_cpu_explicit_panel_vault(
        vault_dir: impl Into<PathBuf>,
    ) -> Result<Self, EngineCalyxContentError> {
        let vault_dir = vault_dir.into();
        let state = load_cpu_explicit_panel_state(&vault_dir)?;
        Ok(Self {
            source: EngineContentMeasurementSource::Preloaded {
                label: format!("vault_cpu_explicit:{}", normalized_path(&vault_dir)),
                state: Arc::new(state),
            },
            min_learned_lenses: DEFAULT_GATE_PANEL_LENSES,
            min_association_families: ENGINE_CONTENT_MIN_ASSOCIATION_FAMILIES,
        })
    }

    pub fn from_preloaded_state(label: impl Into<String>, state: VaultPanelState) -> Self {
        Self {
            source: EngineContentMeasurementSource::Preloaded {
                label: label.into(),
                state: Arc::new(state),
            },
            min_learned_lenses: DEFAULT_GATE_PANEL_LENSES,
            min_association_families: ENGINE_CONTENT_MIN_ASSOCIATION_FAMILIES,
        }
    }

    pub fn with_min_learned_lenses(mut self, min_learned_lenses: usize) -> Self {
        self.min_learned_lenses = min_learned_lenses;
        self
    }

    fn load_state(&self) -> Result<(Arc<VaultPanelState>, String), EngineCalyxContentError> {
        match &self.source {
            EngineContentMeasurementSource::CanonicalCpuExplicitVault => {
                let vault_dir = resolve_engine_content_panel_vault().map_err(|error| {
                    measurement_failed("canonical_calyx_path", error.to_string())
                })?;
                let state = load_cpu_explicit_panel_state(&vault_dir)?;
                Ok((
                    Arc::new(state),
                    format!("vault_cpu_explicit:{}", normalized_path(&vault_dir)),
                ))
            }
            EngineContentMeasurementSource::Vault(vault_dir) => {
                let state = load_vault_panel_state(vault_dir).map_err(|error| {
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
                Ok((
                    Arc::new(state),
                    format!("vault:{}", normalized_path(vault_dir)),
                ))
            }
            EngineContentMeasurementSource::CpuExplicitVault(vault_dir) => {
                let state = load_cpu_explicit_panel_state(vault_dir)?;
                Ok((
                    Arc::new(state),
                    format!("vault_cpu_explicit:{}", normalized_path(vault_dir)),
                ))
            }
            EngineContentMeasurementSource::Preloaded { label, state } => {
                Ok((state.clone(), label.clone()))
            }
        }
    }

    fn source_label(&self) -> String {
        match &self.source {
            EngineContentMeasurementSource::CanonicalCpuExplicitVault => {
                format!("canonical_vault_index:{ENGINE_CONTENT_PANEL_VAULT_NAME}")
            }
            EngineContentMeasurementSource::Vault(vault_dir) => {
                format!("vault:{}", normalized_path(vault_dir))
            }
            EngineContentMeasurementSource::CpuExplicitVault(vault_dir) => {
                format!("vault_cpu_explicit:{}", normalized_path(vault_dir))
            }
            EngineContentMeasurementSource::Preloaded { label, .. } => label.clone(),
        }
    }
}

pub(crate) fn measure_content_record(
    database: &EngineCalyxDatabase,
    measurement: &EngineContentMeasurementConfig,
    record: &EngineContentRecord,
    input_bytes: Vec<u8>,
    source_pointer: String,
    input_hash: [u8; 32],
) -> Result<(Constellation, EngineContentMeasurementReadback), EngineCalyxContentError> {
    let input = Input::new(Modality::Text, input_bytes).with_pointer(&source_pointer);
    let (panel_state, panel_source) = measurement.load_state()?;
    let gate = validate_measurement_gate(&panel_state, measurement)?;
    measure_content_constellation(MeasureContentConstellationArgs {
        database,
        record,
        state: &panel_state,
        panel_source: &panel_source,
        gate: &gate,
        measurement,
        input,
        input_hash,
    })
}

#[derive(Clone, Debug)]
struct MeasurementGate {
    learned_slots: Vec<MeasuredSlot>,
    association_families: Vec<String>,
}

#[derive(Clone, Debug)]
struct MeasuredSlot {
    slot_id: SlotId,
    name: String,
}

fn validate_measurement_gate(
    state: &VaultPanelState,
    measurement: &EngineContentMeasurementConfig,
) -> Result<MeasurementGate, EngineCalyxContentError> {
    let mut learned_slots = Vec::new();
    let mut families = BTreeSet::new();
    for slot in &state.panel.slots {
        if !content_text_slot(slot) || !state.registry.contains(slot.lens_id) {
            continue;
        }
        let Some(spec) = state.registry.lens_spec(slot.lens_id) else {
            continue;
        };
        if signal_kind_from_spec(spec) != CapabilitySignalKind::LearnedEncoder {
            continue;
        }
        learned_slots.push(MeasuredSlot {
            slot_id: slot.slot_id,
            name: spec.name.clone(),
        });
        families.insert(a37_association_family(&spec.name).to_string());
    }
    if learned_slots.len() < measurement.min_learned_lenses {
        return Err(measurement_failed(
            "panel_gate",
            format!(
                "content ingest requires at least {} active text learned-encoder lenses; panel v{} has {}",
                measurement.min_learned_lenses,
                state.panel.version,
                learned_slots.len()
            ),
        ));
    }
    if families.len() < measurement.min_association_families {
        return Err(measurement_failed(
            "panel_gate",
            format!(
                "content ingest requires at least {} learned association families; panel v{} has {}",
                measurement.min_association_families,
                state.panel.version,
                families.len()
            ),
        ));
    }
    Ok(MeasurementGate {
        learned_slots,
        association_families: families.into_iter().collect(),
    })
}

struct MeasureContentConstellationArgs<'a> {
    database: &'a EngineCalyxDatabase,
    record: &'a EngineContentRecord,
    state: &'a VaultPanelState,
    panel_source: &'a str,
    gate: &'a MeasurementGate,
    measurement: &'a EngineContentMeasurementConfig,
    input: Input,
    input_hash: [u8; 32],
}

fn measure_content_constellation(
    args: MeasureContentConstellationArgs<'_>,
) -> Result<(Constellation, EngineContentMeasurementReadback), EngineCalyxContentError> {
    let MeasureContentConstellationArgs {
        database,
        record,
        state,
        panel_source,
        gate,
        measurement,
        input,
        input_hash,
    } = args;
    let measured_slot_ids = gate
        .learned_slots
        .iter()
        .map(|slot| slot.slot_id)
        .collect::<BTreeSet<_>>();
    let mut slots = BTreeMap::new();
    let mut degraded = false;
    for slot in &state.panel.slots {
        let vector = if slot.state != SlotState::Active {
            absent(AbsentReason::LensInactive)
        } else if slot.modality != input.modality {
            absent(AbsentReason::NotApplicable)
        } else if !state.registry.contains(slot.lens_id) {
            return Err(measurement_failed(
                "measure_slot",
                format!(
                    "active text slot {} lens {} is not registered",
                    slot.slot_key.key(),
                    slot.lens_id
                ),
            ));
        } else {
            let vector = state
                .registry
                .measure(slot.lens_id, &input)
                .map_err(|error| {
                    measurement_failed(
                        "measure_slot",
                        format!(
                            "slot {} lens {} failed: {}: {}",
                            slot.slot_key.key(),
                            slot.lens_id,
                            error.code,
                            error.message
                        ),
                    )
                })?;
            if measured_slot_ids.contains(&slot.slot_id) && vector.is_absent() {
                return Err(measurement_failed(
                    "measure_slot",
                    format!(
                        "learned slot {} lens {} returned absent instead of a vector",
                        slot.slot_key.key(),
                        slot.lens_id
                    ),
                ));
            }
            vector
        };
        degraded |= slot.counts_toward_degraded(input.modality) && vector.is_absent();
        slots.insert(slot.slot_id, vector);
    }
    let grounded_anchors = grounded_anchors(record);
    let dropped_synthetic_anchor_count = record.anchors.len() - grounded_anchors.len();
    let cx_id = CxId::from_input(&input.bytes, state.panel.version, ENGINE_CONTENT_VAULT_SALT);
    let vault_id = database
        .config()
        .vault_id
        .parse::<VaultId>()
        .map_err(|error| EngineCalyxContentError::InvalidContent {
            field: "vault_id".to_string(),
            reason: error.to_string(),
        })?;
    let learned_slot_ids = gate
        .learned_slots
        .iter()
        .map(|slot| slot.slot_id)
        .collect::<Vec<_>>();
    let frozen_roster =
        measured_frozen_roster(state, ENGINE_CONTENT_PANEL_TEMPLATE, &learned_slot_ids)?;
    let measurement_readback = EngineContentMeasurementReadback {
        schema: ENGINE_CALYX_CONTENT_MEASUREMENT_SCHEMA.to_string(),
        panel_template: ENGINE_CONTENT_PANEL_TEMPLATE.to_string(),
        panel_source: panel_source.to_string(),
        panel_version: state.panel.version,
        input_modality: "text".to_string(),
        min_learned_lenses: measurement.min_learned_lenses,
        measured_learned_lenses: gate.learned_slots.len(),
        min_association_families: measurement.min_association_families,
        association_family_count: gate.association_families.len(),
        association_families: gate.association_families.clone(),
        measured_slot_ids: gate
            .learned_slots
            .iter()
            .map(|slot| slot.slot_id.get())
            .collect(),
        measured_lens_names: gate
            .learned_slots
            .iter()
            .map(|slot| slot.name.clone())
            .collect(),
        frozen_roster,
        dropped_synthetic_anchor_count,
        sufficiency_state: "not_measured_single_entity".to_string(),
        sufficiency_reason: "Assay ensemble sufficiency requires a labeled anchor corpus; single-entity content ingest persists measurement provenance and remains ungrounded until real outcome anchors exist".to_string(),
    };
    let mut metadata = BTreeMap::new();
    metadata.insert(
        "measurement_schema".to_string(),
        ENGINE_CALYX_CONTENT_MEASUREMENT_SCHEMA.to_string(),
    );
    metadata.insert(
        "measurement_panel_source".to_string(),
        panel_source.to_string(),
    );
    metadata.insert(
        "measurement_learned_lens_count".to_string(),
        gate.learned_slots.len().to_string(),
    );
    metadata.insert(
        "measurement_association_family_count".to_string(),
        gate.association_families.len().to_string(),
    );
    metadata.insert(
        "measurement_sufficiency_state".to_string(),
        measurement_readback.sufficiency_state.clone(),
    );
    metadata.insert(
        "measurement_input_modality".to_string(),
        measurement_readback.input_modality.clone(),
    );
    metadata.insert(
        "synthetic_testpass_anchors_dropped".to_string(),
        dropped_synthetic_anchor_count.to_string(),
    );
    Ok((
        Constellation {
            cx_id,
            vault_id,
            panel_version: state.panel.version,
            created_at: ENGINE_CONTENT_CREATED_AT,
            input_ref: InputRef {
                hash: input_hash,
                pointer: input.pointer,
                redacted: false,
            },
            modality: input.modality,
            slots,
            scalars: BTreeMap::new(),
            metadata,
            anchors: grounded_anchors.clone(),
            provenance: LedgerRef {
                seq: 0,
                hash: input_hash,
            },
            flags: CxFlags {
                ungrounded: grounded_anchors.is_empty(),
                degraded,
                novel_region: false,
                redacted_input: false,
            },
        },
        measurement_readback,
    ))
}

fn content_text_slot(slot: &Slot) -> bool {
    slot.state == SlotState::Active
        && slot.modality == Modality::Text
        && !slot.retrieval_only
        && !slot.excluded_from_dedup
}

fn grounded_anchors(record: &EngineContentRecord) -> Vec<Anchor> {
    record
        .anchors
        .iter()
        .filter(|anchor| anchor.kind != AnchorKind::TestPass)
        .cloned()
        .collect()
}

fn absent(reason: AbsentReason) -> SlotVector {
    SlotVector::Absent { reason }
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

fn normalized_path(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}
