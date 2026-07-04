use crate::Registry;
use crate::panels::{PanelLensRuntime, PanelTemplate, instantiate_panel};
use crate::profile::{
    CapabilityGateDecision, CapabilityGateEvaluation, CapabilityGatePolicy,
    CapabilityGateThresholds, ProfileProbe, evaluate_capability_gate_with_policy,
    max_panel_pairwise_correlation, profile_slot_with_assay,
};
use crate::spec::LensHealth;
use crate::swap::{LifecycleOutcome, SwapController};
use calyx_assay::store::{AssayCacheKey, AssayStore, AssaySubject};
use calyx_core::{
    CalyxError, LensId, Modality, Panel, QuantPolicy, Slot, SlotId, SlotKey, SlotResource,
    SlotState, Ts,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelDiff {
    pub added: Vec<SlotId>,
    pub retired: Vec<SlotId>,
    pub unchanged: Vec<SlotId>,
    pub panel_version: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelSlotListing {
    pub slot_id: SlotId,
    pub key: String,
    pub lens_id: LensId,
    pub state: SlotState,
    pub quant: QuantPolicy,
    pub resource: SlotResource,
    pub bits_about: Option<f32>,
    pub health: LensHealth,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelCapabilityGateOutcome {
    pub slot_id: SlotId,
    pub lens_id: LensId,
    pub decision: CapabilityGateDecision,
    pub state: SlotState,
    pub panel_version: u32,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelCapabilityGateDecisionCounts {
    pub admit: usize,
    pub park: usize,
    pub retire: usize,
}

impl PanelCapabilityGateDecisionCounts {
    fn record(&mut self, decision: CapabilityGateDecision) {
        match decision {
            CapabilityGateDecision::Admit => self.admit += 1,
            CapabilityGateDecision::Park => self.park += 1,
            CapabilityGateDecision::Retire => self.retire += 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelCapabilityGateRun {
    pub evaluations: Vec<CapabilityGateEvaluation>,
    pub outcomes: Vec<PanelCapabilityGateOutcome>,
    pub decision_counts: PanelCapabilityGateDecisionCounts,
    pub panel_version: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelCapabilityGateModalityProbes {
    pub modality: Modality,
    pub probes: Vec<ProfileProbe>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelCapabilityGateSlotProbes {
    pub slot_key: String,
    pub probes: Vec<ProfileProbe>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelCapabilityGateProbeSet {
    pub modalities: Vec<PanelCapabilityGateModalityProbes>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<PanelCapabilityGateSlotProbes>,
}

impl PanelCapabilityGateProbeSet {
    pub fn new(modalities: Vec<PanelCapabilityGateModalityProbes>) -> Self {
        Self {
            modalities,
            slots: Vec::new(),
        }
    }

    pub fn with_slot_probes(
        modalities: Vec<PanelCapabilityGateModalityProbes>,
        slots: Vec<PanelCapabilityGateSlotProbes>,
    ) -> Self {
        Self { modalities, slots }
    }

    fn selection_for(&self, slot: &Slot) -> calyx_core::Result<PanelCapabilityProbeSelection<'_>> {
        if let Some(entry) = self
            .slots
            .iter()
            .find(|entry| entry.slot_key == slot.slot_key.key())
        {
            if entry.probes.is_empty() {
                return Err(CalyxError::assay_insufficient_samples(format!(
                    "capability gate empty probes for slot key {}",
                    slot.slot_key.key()
                )));
            }
            return Ok(PanelCapabilityProbeSelection {
                probes: &entry.probes,
                source: PanelCapabilityProbeSource::SlotKey(entry.slot_key.clone()),
            });
        }
        let probes = self
            .modalities
            .iter()
            .find(|entry| entry.modality == slot.modality)
            .map(|entry| entry.probes.as_slice())
            .ok_or_else(|| {
                CalyxError::assay_insufficient_samples(format!(
                    "capability gate missing probes for modality {:?}",
                    slot.modality
                ))
            })?;
        if probes.is_empty() {
            return Err(CalyxError::assay_insufficient_samples(format!(
                "capability gate empty probes for modality {:?}",
                slot.modality
            )));
        }
        Ok(PanelCapabilityProbeSelection {
            probes,
            source: PanelCapabilityProbeSource::Modality(slot.modality),
        })
    }

    fn source_for_slot(&self, slot: &Slot) -> PanelCapabilityProbeSource {
        self.slots
            .iter()
            .find(|entry| entry.slot_key == slot.slot_key.key())
            .map(|entry| PanelCapabilityProbeSource::SlotKey(entry.slot_key.clone()))
            .unwrap_or(PanelCapabilityProbeSource::Modality(slot.modality))
    }
}

struct PanelCapabilityProbeSelection<'a> {
    probes: &'a [ProfileProbe],
    source: PanelCapabilityProbeSource,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PanelCapabilityProbeSource {
    Modality(Modality),
    SlotKey(String),
}

pub const CALYX_PANEL_LENS_MISSING: &str = "CALYX_PANEL_LENS_MISSING";
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppliedPanelTemplate {
    pub template_name: String,
    pub diff: PanelDiff,
    pub resolved_lenses: Vec<ResolvedPanelLens>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedPanelLens {
    pub slot_key: String,
    pub lens_name: String,
    pub lens_id: LensId,
}

pub fn list_panel(panel: &Panel, registry: &Registry) -> Vec<PanelSlotListing> {
    panel
        .slots
        .iter()
        .map(|slot| listing_for_slot(slot, registry))
        .collect()
}

pub fn apply_panel_template(
    panel: &mut Panel,
    registry: &Registry,
    template: &PanelTemplate,
    now: Ts,
) -> calyx_core::Result<AppliedPanelTemplate> {
    let mut target = instantiate_panel(template, now);
    let resolved_lenses = resolve_registry_slots(&mut target.panel, registry, template)?;
    let diff = swap_panel_to_target(panel, &target.panel, now);
    Ok(AppliedPanelTemplate {
        template_name: template.name.clone(),
        diff,
        resolved_lenses,
    })
}

pub fn apply_capability_gate(
    controller: &mut SwapController,
    slot_id: SlotId,
    evaluation: &CapabilityGateEvaluation,
    now: Ts,
) -> calyx_core::Result<PanelCapabilityGateOutcome> {
    let slot = controller
        .panel()
        .slots
        .iter()
        .find(|slot| slot.slot_id == slot_id)
        .ok_or_else(|| CalyxError::registry_unavailable(format!("slot {slot_id} not in panel")))?;
    if slot.lens_id != evaluation.lens_id {
        return Err(CalyxError::registry_unavailable(format!(
            "capability gate lens {} does not match slot {} lens {}",
            evaluation.lens_id, slot_id, slot.lens_id
        )));
    }

    let lifecycle = match evaluation.decision {
        CapabilityGateDecision::Admit if slot.state == SlotState::Active => LifecycleOutcome {
            slot_id,
            lens_id: slot.lens_id,
            state: slot.state,
            panel_version: controller.panel().version,
        },
        CapabilityGateDecision::Admit => controller.unpark_lens(slot_id, now)?,
        CapabilityGateDecision::Park => controller.park_lens(slot_id, now)?,
        CapabilityGateDecision::Retire => controller.retire_lens(slot_id, now)?,
    };

    Ok(PanelCapabilityGateOutcome {
        slot_id,
        lens_id: lifecycle.lens_id,
        decision: evaluation.decision,
        state: lifecycle.state,
        panel_version: lifecycle.panel_version,
        reason: evaluation.reason.clone(),
    })
}

pub fn apply_panel_capability_gates(
    controller: &mut SwapController,
    registry: &Registry,
    probes: &[ProfileProbe],
    assay_store: &AssayStore,
    cache_key: &AssayCacheKey,
    thresholds: CapabilityGateThresholds,
    policy: CapabilityGatePolicy,
    now: Ts,
) -> calyx_core::Result<PanelCapabilityGateRun> {
    let original_panel = controller.panel().clone();
    let mut modalities = original_panel
        .slots
        .iter()
        .filter(|slot| slot.state != SlotState::Retired)
        .map(|slot| slot.modality)
        .collect::<Vec<_>>();
    modalities.sort_by_key(|modality| format!("{modality:?}"));
    modalities.dedup();
    if modalities.len() != 1 {
        return Err(CalyxError::assay_insufficient_samples(
            "homogeneous capability gate probes require a single-modality panel; use PanelCapabilityGateProbeSet for mixed panels",
        ));
    }
    let probe_set = PanelCapabilityGateProbeSet::new(vec![PanelCapabilityGateModalityProbes {
        modality: modalities[0],
        probes: probes.to_vec(),
    }]);
    apply_panel_capability_gates_with_probe_set(
        controller,
        registry,
        &probe_set,
        assay_store,
        cache_key,
        thresholds,
        policy,
        now,
    )
}

pub fn apply_panel_capability_gates_with_probe_set(
    controller: &mut SwapController,
    registry: &Registry,
    probe_set: &PanelCapabilityGateProbeSet,
    assay_store: &AssayStore,
    cache_key: &AssayCacheKey,
    thresholds: CapabilityGateThresholds,
    policy: CapabilityGatePolicy,
    now: Ts,
) -> calyx_core::Result<PanelCapabilityGateRun> {
    thresholds.validate()?;
    policy.validate()?;
    let original_panel = controller.panel().clone();
    let gate_slots = original_panel
        .slots
        .iter()
        .filter(|slot| slot.state != SlotState::Retired)
        .cloned()
        .collect::<Vec<_>>();
    if gate_slots.is_empty() {
        return Err(CalyxError::registry_unavailable(
            "capability gate requires a non-retired panel slot",
        ));
    }

    let mut planned = Vec::with_capacity(gate_slots.len());
    for slot in &gate_slots {
        let selection = probe_set
            .selection_for(slot)
            .map_err(|err| capability_gate_slot_error(slot, "select probes", err))?;
        let card =
            profile_slot_with_assay(registry, slot, selection.probes, assay_store, cache_key)
                .map_err(|err| capability_gate_slot_error(slot, "profile lens", err))?;
        let comparable_panel =
            panel_for_probe_source(&original_panel, probe_set, &selection.source);
        let max_pairwise_corr = max_panel_pairwise_correlation(
            registry,
            &comparable_panel,
            slot.lens_id,
            Some(slot.slot_id),
            selection.probes,
        )
        .map_err(|err| capability_gate_slot_error(slot, "compute pairwise correlation", err))?;
        let evaluation =
            evaluate_capability_gate_with_policy(card, max_pairwise_corr, thresholds, policy)
                .map_err(|err| capability_gate_slot_error(slot, "evaluate gate", err))?;
        planned.push((slot.clone(), evaluation));
    }

    let mut evaluations = Vec::with_capacity(planned.len());
    let mut outcomes = Vec::with_capacity(planned.len());
    let mut decision_counts = PanelCapabilityGateDecisionCounts::default();
    for (slot, evaluation) in planned {
        let outcome = apply_capability_gate(controller, slot.slot_id, &evaluation, now)
            .map_err(|err| capability_gate_slot_error(&slot, "apply gate", err))?;
        decision_counts.record(evaluation.decision);
        evaluations.push(evaluation);
        outcomes.push(outcome);
    }

    Ok(PanelCapabilityGateRun {
        evaluations,
        outcomes,
        decision_counts,
        panel_version: controller.panel().version,
    })
}

fn panel_for_probe_source(
    panel: &Panel,
    probe_set: &PanelCapabilityGateProbeSet,
    source: &PanelCapabilityProbeSource,
) -> Panel {
    Panel {
        version: panel.version,
        slots: panel
            .slots
            .iter()
            .filter(|slot| probe_set.source_for_slot(slot) == *source)
            .cloned()
            .collect(),
        created_at: panel.created_at,
        kernel_ref: panel.kernel_ref.clone(),
        guard_ref: panel.guard_ref.clone(),
    }
}

fn capability_gate_slot_error(slot: &Slot, operation: &str, err: CalyxError) -> CalyxError {
    CalyxError {
        code: err.code,
        message: format!(
            "capability gate {operation} failed for slot {} key {} lens {} modality {:?}: {}",
            slot.slot_id,
            slot.slot_key.key(),
            slot.lens_id,
            slot.modality,
            err.message
        ),
        remediation: err.remediation,
    }
}

pub fn list_panel_with_assay(
    panel: &Panel,
    registry: &Registry,
    assay_store: &AssayStore,
    cache_key: &AssayCacheKey,
) -> Vec<PanelSlotListing> {
    panel
        .slots
        .iter()
        .map(|slot| {
            let mut listing = listing_for_slot(slot, registry);
            if let Some(row) =
                assay_store.get(cache_key, &AssaySubject::Lens { slot: slot.slot_id })
            {
                listing.bits_about = Some(row.estimate.bits);
            }
            listing
        })
        .collect()
}

pub fn swap_panel(panel: &mut Panel, template: &PanelTemplate, now: Ts) -> PanelDiff {
    let target = instantiate_panel(template, now);
    swap_panel_to_target(panel, &target.panel, now)
}

pub fn swap_panel_to_target(panel: &mut Panel, target: &Panel, now: Ts) -> PanelDiff {
    let target_ids = target
        .slots
        .iter()
        .map(|slot| slot.lens_id)
        .collect::<Vec<_>>();
    let mut added = Vec::new();
    let mut retired = Vec::new();
    let mut unchanged = Vec::new();

    for slot in &mut panel.slots {
        if target_ids.contains(&slot.lens_id) && slot.state != SlotState::Retired {
            unchanged.push(slot.slot_id);
        } else if slot.state != SlotState::Retired {
            slot.state = SlotState::Retired;
            retired.push(slot.slot_id);
        }
    }

    let mut next_id = panel
        .slots
        .iter()
        .map(|slot| slot.slot_id.get())
        .max()
        .map_or(0, |id| id.saturating_add(1));
    for target_slot in &target.slots {
        let exists = panel
            .slots
            .iter()
            .any(|slot| slot.lens_id == target_slot.lens_id && slot.state != SlotState::Retired);
        if exists {
            continue;
        }
        let slot_id = SlotId::new(next_id);
        next_id = next_id.saturating_add(1);
        panel.slots.push(cloned_target_slot(target_slot, slot_id));
        added.push(slot_id);
    }

    if !added.is_empty() || !retired.is_empty() {
        panel.version = panel.version.saturating_add(1);
        panel.created_at = now;
        for slot in &mut panel.slots {
            if added.contains(&slot.slot_id) {
                slot.added_at_panel_version = panel.version;
            }
        }
    }

    PanelDiff {
        added,
        retired,
        unchanged,
        panel_version: panel.version,
    }
}

fn resolve_registry_slots(
    panel: &mut Panel,
    registry: &Registry,
    template: &PanelTemplate,
) -> calyx_core::Result<Vec<ResolvedPanelLens>> {
    let mut resolved = Vec::new();
    for (slot, spec) in panel.slots.iter_mut().zip(&template.slots) {
        let PanelLensRuntime::Registry { name } = &spec.runtime else {
            continue;
        };
        let lens_id = registry
            .find_lens_by_name(name)
            .ok_or_else(|| panel_lens_missing(&template.name, &spec.name, name))?;
        let contract = registry
            .frozen_contract(lens_id)
            .ok_or_else(|| panel_lens_missing(&template.name, &spec.name, name))?;
        if contract.shape() != spec.output {
            return Err(CalyxError::lens_dim_mismatch(format!(
                "panel {} slot {} shape {:?} != lens {} frozen {:?}",
                template.name,
                spec.name,
                spec.output,
                name,
                contract.shape()
            )));
        }
        if contract.modality() != spec.modality {
            return Err(CalyxError::lens_dim_mismatch(format!(
                "panel {} slot {} modality {:?} != lens {} frozen {:?}",
                template.name,
                spec.name,
                spec.modality,
                name,
                contract.modality()
            )));
        }
        slot.lens_id = lens_id;
        slot.quant = registry
            .lens_spec(lens_id)
            .map_or(QuantPolicy::None, |spec| spec.quant_default);
        resolved.push(ResolvedPanelLens {
            slot_key: spec.name.clone(),
            lens_name: name.clone(),
            lens_id,
        });
    }
    Ok(resolved)
}

fn panel_lens_missing(template: &str, slot: &str, lens_name: &str) -> CalyxError {
    CalyxError {
        code: CALYX_PANEL_LENS_MISSING,
        message: format!(
            "panel {template} slot {slot} references missing or unconverted lens {lens_name}"
        ),
        remediation: "convert and register the missing lens before applying the panel",
    }
}

fn cloned_target_slot(target: &Slot, slot_id: SlotId) -> Slot {
    let mut slot = target.clone();
    slot.slot_id = slot_id;
    slot.slot_key = SlotKey::new(slot_id, target.slot_key.key().to_string());
    slot
}

fn listing_for_slot(slot: &Slot, registry: &Registry) -> PanelSlotListing {
    PanelSlotListing {
        slot_id: slot.slot_id,
        key: slot.slot_key.key().to_string(),
        lens_id: slot.lens_id,
        state: slot.state,
        quant: slot.quant,
        resource: slot.resource.clone(),
        bits_about: slot_bits(slot),
        health: registry
            .health(slot.lens_id)
            .unwrap_or_else(|err| missing_slot_health(slot, err)),
    }
}

fn missing_slot_health(slot: &Slot, err: CalyxError) -> LensHealth {
    if is_builtin_temporal_slot(slot) {
        return LensHealth::Loaded;
    }
    LensHealth::Failing {
        code: "CALYX_LENS_UNREACHABLE".to_string(),
        reason: err.message,
    }
}

fn is_builtin_temporal_slot(slot: &Slot) -> bool {
    slot.modality == Modality::Structured
        && slot.retrieval_only
        && slot.excluded_from_dedup
        && matches!(
            slot.slot_key.key(),
            "E2_recency" | "E3_periodic" | "E4_positional"
        )
}

fn slot_bits(slot: &Slot) -> Option<f32> {
    slot.bits_about
        .values()
        .map(|signal| signal.bits)
        .max_by(|left, right| left.total_cmp(right))
}

#[cfg(test)]
mod tests;
