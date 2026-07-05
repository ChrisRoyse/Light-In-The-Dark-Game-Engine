use std::collections::{BTreeMap, BTreeSet};

use calyx_assay::{
    CALYX_TC_INSUFFICIENT_SAMPLES, DEFAULT_TC_BOOTSTRAP_RESAMPLES, DeficitRoutingContext,
    DeficitSuggestedAction, EstimatorKind, MIN_ASSAY_SAMPLES, MiEstimate, NeffReport,
    ObservationScope, PanelSufficiency, SlotAttribution, TCResult, TotalCorrelationConfig,
    contract::MIN_SIGNAL_BITS,
    entropy_bits as discrete_entropy_bits, ksg_mi_continuous_discrete_with_anchor,
    ksg_mi_continuous_with_anchor, panel_sufficiency_with_anchor_and_context,
    per_sensor_attribution, stable_rank,
    store::{AssayCacheKey, AssayStore, AssaySubject},
    total_correlation_with_config, trust_for_anchor,
};
use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::{AsterVault, encode::decode_constellation_base};
use calyx_core::{
    Anchor, AnchorKind, AnchorValue, CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Clock, CxId,
    FixedClock, Modality, Panel, Result, Slot, SlotId, SlotState, SlotVector, Ts, VaultStore,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::profile::{
    CapabilityCard, CapabilityGateDecision, CapabilityGateEvaluation, CapabilityGatePolicy,
    CapabilityGateThresholds, CapabilitySignalKind, CostMetrics, CoverageMetrics, MetricSource,
    SeparationMetrics, SpreadMetrics, evaluate_capability_gate_with_policy, signal_kind_from_spec,
};
use crate::swap::SwapController;
use crate::{Registry, panel_ops::apply_capability_gate};

pub const STRUCTURED_ASSAY_SCHEMA_VERSION: u32 = 1;
pub const STRUCTURED_ASSAY_PROVENANCE: &str = "calyx-registry-structured-assay";
pub const STRUCTURED_PANEL_SUFFICIENCY_SCHEMA_VERSION: u32 = 1;
pub const STRUCTURED_PANEL_SUFFICIENCY_PROVENANCE: &str =
    "calyx-registry-structured-panel-sufficiency";
pub const STRUCTURED_PANEL_REDUNDANCY_SCHEMA_VERSION: u32 = 1;
pub const STRUCTURED_PANEL_REDUNDANCY_PROVENANCE: &str =
    "calyx-registry-structured-panel-redundancy";
pub const CALYX_STRUCTURED_ASSAY_INVALID_METRIC: &str = "CALYX_STRUCTURED_ASSAY_INVALID_METRIC";
const SUFFICIENCY_METRIC_EPSILON: f32 = 1e-6;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredPanelAssayConfig {
    pub anchor: AnchorKind,
    pub corpus_shard: String,
    #[serde(default = "default_ksg_k")]
    pub k: usize,
    #[serde(default)]
    pub thresholds: CapabilityGateThresholds,
    #[serde(default = "CapabilityGatePolicy::structured_game_panel")]
    pub policy: CapabilityGatePolicy,
}

impl StructuredPanelAssayConfig {
    pub fn new(anchor: AnchorKind, corpus_shard: impl Into<String>) -> Self {
        Self {
            anchor,
            corpus_shard: corpus_shard.into(),
            k: default_ksg_k(),
            thresholds: CapabilityGateThresholds::default(),
            policy: CapabilityGatePolicy::structured_game_panel(),
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.corpus_shard.trim().is_empty() {
            return Err(CalyxError::assay_insufficient_samples(
                "structured assay corpus_shard must be non-empty",
            ));
        }
        if self.k == 0 {
            return Err(CalyxError::assay_insufficient_samples(
                "structured assay k must be greater than zero",
            ));
        }
        self.thresholds.validate()?;
        self.policy.validate()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredLensAssayRow {
    pub slot_id: SlotId,
    pub slot_key: String,
    pub lens_id: calyx_core::LensId,
    pub estimate: MiEstimate,
    pub max_pairwise_corr: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredPanelAssayGateRun {
    pub cache_key: AssayCacheKey,
    pub source_snapshot_seq: u64,
    pub assay_write_seq: u64,
    pub sample_count: usize,
    pub outcome_summary: StructuredOutcomeSummary,
    pub persisted_rows: usize,
    pub lens_rows: Vec<StructuredLensAssayRow>,
    pub evaluations: Vec<CapabilityGateEvaluation>,
    pub outcomes: Vec<crate::panel_ops::PanelCapabilityGateOutcome>,
    pub decision_counts: crate::panel_ops::PanelCapabilityGateDecisionCounts,
    pub panel_version: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredPanelSufficiencyRun {
    pub cache_key: AssayCacheKey,
    pub source_snapshot_seq: u64,
    pub estimate_write_seq: u64,
    pub sufficiency_write_seq: u64,
    pub sample_count: usize,
    pub outcome_summary: StructuredOutcomeSummary,
    pub outcome_entropy: MiEstimate,
    pub panel_estimate: MiEstimate,
    pub sufficiency: PanelSufficiency,
    pub persisted_estimate_rows: usize,
    pub persisted_sufficiency_rows: usize,
    pub lens_rows: Vec<StructuredLensAssayRow>,
    pub deficit_routes: Vec<StructuredDeficitRoute>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredPanelRedundancyConfig {
    pub assay: StructuredPanelAssayConfig,
    #[serde(default = "default_tc_bootstrap_resamples")]
    pub tc_bootstrap_resamples: usize,
}

impl StructuredPanelRedundancyConfig {
    pub fn new(anchor: AnchorKind, corpus_shard: impl Into<String>) -> Self {
        Self {
            assay: StructuredPanelAssayConfig::new(anchor, corpus_shard),
            tc_bootstrap_resamples: default_tc_bootstrap_resamples(),
        }
    }

    pub fn with_tc_bootstrap_resamples(mut self, tc_bootstrap_resamples: usize) -> Self {
        self.tc_bootstrap_resamples = tc_bootstrap_resamples;
        self
    }

    pub fn validate(&self) -> Result<()> {
        self.assay.validate()?;
        if self.tc_bootstrap_resamples == 0 {
            return Err(CalyxError::assay_insufficient_samples(
                "structured panel redundancy requires tc_bootstrap_resamples > 0",
            ));
        }
        Ok(())
    }

    fn tc_config(&self) -> TotalCorrelationConfig {
        TotalCorrelationConfig {
            k: self.assay.k,
            bootstrap_resamples: self.tc_bootstrap_resamples,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredPanelRedundancyRun {
    pub cache_key: AssayCacheKey,
    pub source_snapshot_seq: u64,
    pub redundancy_write_seq: u64,
    pub sample_count: usize,
    pub slot_count: usize,
    pub tc_result: TCResult,
    pub n_eff_report: NeffReport,
    pub redundancy_pairs: Vec<StructuredRedundancyPair>,
    pub slot_decisions: Vec<StructuredRedundancySlotDecision>,
    pub decision_counts: crate::panel_ops::PanelCapabilityGateDecisionCounts,
    pub persisted_rows: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredRedundancyPair {
    pub a: SlotId,
    pub b: SlotId,
    pub a_key: String,
    pub b_key: String,
    pub corr: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredRedundancySlotDecision {
    pub slot_id: SlotId,
    pub slot_key: String,
    pub lens_id: calyx_core::LensId,
    pub marginal_bits: f32,
    pub max_pairwise_corr: f32,
    pub decision: CapabilityGateDecision,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredDeficitRoute {
    pub anchor_id: String,
    pub slot_id: Option<SlotId>,
    pub slot_key: Option<String>,
    pub lens_id: Option<calyx_core::LensId>,
    pub modality: Option<Modality>,
    pub deficit_bits: f32,
    pub suggested_action: DeficitSuggestedAction,
    pub reason: String,
    pub propose_lens_ready: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructuredOutcomeType {
    Discrete,
    Continuous,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredOutcomeSummary {
    pub outcome_type: StructuredOutcomeType,
    pub classes: Vec<String>,
    pub value_dim: usize,
}

pub fn apply_structured_panel_assay_gates<C>(
    vault: &AsterVault<C>,
    controller: &mut SwapController,
    registry: &Registry,
    config: StructuredPanelAssayConfig,
    now: Ts,
) -> Result<StructuredPanelAssayGateRun>
where
    C: Clock,
{
    config.validate()?;
    let original_panel = controller.panel().clone();
    let gate_slots = non_retired_slots(&original_panel)?;
    let source = read_structured_assay_samples(vault, &original_panel, &gate_slots, &config)?;
    let cache_key = AssayCacheKey::scoped(
        original_panel.version,
        config.corpus_shard.clone(),
        vault.vault_id(),
        config.anchor.clone(),
    );
    let plans = compute_lens_assay_plans(&gate_slots, &source, &config)?;
    for plan in &plans {
        registry
            .health(plan.slot.lens_id)
            .map_err(|err| structured_assay_slot_error(&plan.slot, "preflight lens health", err))?;
    }
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    let mut assay_store = AssayStore::default();
    for plan in &plans {
        let payload = assay_payload(plan, &source, &config)?;
        assay_store.put_with_payload(
            cache_key.clone(),
            AssaySubject::Lens {
                slot: plan.slot.slot_id,
            },
            plan.estimate.clone(),
            format!(
                "{STRUCTURED_ASSAY_PROVENANCE} slot={} anchor={} source_snapshot_seq={}",
                plan.slot.slot_key.key(),
                config.anchor.grounding_key(),
                source.snapshot
            ),
            predicted_write_seq,
            payload,
        );
    }
    let persisted_rows = assay_store.persist_to_vault(vault)?;
    let assay_write_seq = vault.latest_seq();
    let loaded_assay = AssayStore::load_from_vault(vault)?;

    let mut planned = Vec::with_capacity(plans.len());
    let mut lens_rows = Vec::with_capacity(plans.len());
    for plan in plans {
        let subject = AssaySubject::Lens {
            slot: plan.slot.slot_id,
        };
        let loaded_row = loaded_assay
            .get(&cache_key, &subject)
            .ok_or_else(|| assay_readback_missing(&plan.slot, &cache_key))?;
        let card = capability_card_from_loaded_row(
            registry,
            &plan,
            &loaded_row.estimate,
            source.sample_count,
            &source.outcome,
        )?;
        let evaluation = evaluate_capability_gate_with_policy(
            card,
            plan.max_pairwise_corr,
            config.thresholds,
            config.policy,
        )
        .map_err(|err| structured_assay_slot_error(&plan.slot, "evaluate gate", err))?;
        lens_rows.push(StructuredLensAssayRow {
            slot_id: plan.slot.slot_id,
            slot_key: plan.slot.slot_key.key().to_string(),
            lens_id: plan.slot.lens_id,
            estimate: loaded_row.estimate.clone(),
            max_pairwise_corr: plan.max_pairwise_corr,
        });
        planned.push((plan.slot, evaluation));
    }

    let mut evaluations = Vec::with_capacity(planned.len());
    let mut outcomes = Vec::with_capacity(planned.len());
    let mut decision_counts = crate::panel_ops::PanelCapabilityGateDecisionCounts::default();
    for (slot, evaluation) in planned {
        let outcome = apply_capability_gate(controller, slot.slot_id, &evaluation, now)
            .map_err(|err| structured_assay_slot_error(&slot, "apply gate", err))?;
        record_decision(&mut decision_counts, evaluation.decision);
        evaluations.push(evaluation);
        outcomes.push(outcome);
    }

    Ok(StructuredPanelAssayGateRun {
        cache_key,
        source_snapshot_seq: source.snapshot,
        assay_write_seq,
        sample_count: source.sample_count,
        outcome_summary: source.outcome.summary(),
        persisted_rows,
        lens_rows,
        evaluations,
        outcomes,
        decision_counts,
        panel_version: controller.panel().version,
    })
}

pub fn measure_structured_panel_sufficiency<C>(
    vault: &AsterVault<C>,
    panel: &Panel,
    config: StructuredPanelAssayConfig,
) -> Result<StructuredPanelSufficiencyRun>
where
    C: Clock,
{
    config.validate()?;
    let gate_slots = non_retired_slots(panel)?;
    let source = read_structured_assay_samples(vault, panel, &gate_slots, &config)?;
    let OutcomeSamples::Discrete { labels, .. } = &source.outcome else {
        return Err(record_schema_error(format!(
            "structured panel sufficiency requires a discrete finite anchor for H(anchor); anchor {} produced a continuous outcome",
            config.anchor.grounding_key()
        )));
    };
    let cache_key = AssayCacheKey::scoped(
        panel.version,
        config.corpus_shard.clone(),
        vault.vault_id(),
        config.anchor.clone(),
    );
    let plans = compute_lens_assay_plans(&gate_slots, &source, &config)?;
    let panel_samples = concatenated_panel_samples(&gate_slots, &source)?;
    let panel_estimate = ksg_mi_continuous_discrete_with_anchor(
        &panel_samples,
        labels,
        config.k,
        &source.representative_anchor,
    )
    .map_err(|err| structured_panel_sufficiency_error("compute panel KSG MI", err))?;
    let outcome_entropy = outcome_entropy_estimate(&source)?;
    validate_panel_sufficiency_bounds(&panel_estimate, &outcome_entropy)?;

    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    let mut estimate_store = AssayStore::default();
    for plan in &plans {
        estimate_store.put_with_payload(
            cache_key.clone(),
            AssaySubject::Lens {
                slot: plan.slot.slot_id,
            },
            plan.estimate.clone(),
            format!(
                "{STRUCTURED_PANEL_SUFFICIENCY_PROVENANCE} lens slot={} anchor={} source_snapshot_seq={}",
                plan.slot.slot_key.key(),
                config.anchor.grounding_key(),
                source.snapshot
            ),
            predicted_write_seq,
            assay_payload(plan, &source, &config)?,
        );
    }
    estimate_store.put_with_payload(
        cache_key.clone(),
        AssaySubject::OutcomeEntropy,
        outcome_entropy.clone(),
        format!(
            "{STRUCTURED_PANEL_SUFFICIENCY_PROVENANCE} outcome_entropy anchor={} source_snapshot_seq={}",
            config.anchor.grounding_key(),
            source.snapshot
        ),
        predicted_write_seq,
        outcome_entropy_payload(&source, &config)?,
    );
    estimate_store.put_with_payload(
        cache_key.clone(),
        AssaySubject::Panel,
        panel_estimate.clone(),
        format!(
            "{STRUCTURED_PANEL_SUFFICIENCY_PROVENANCE} panel anchor={} source_snapshot_seq={}",
            config.anchor.grounding_key(),
            source.snapshot
        ),
        predicted_write_seq,
        panel_estimate_payload(&source, &config, panel_estimate.ci_low)?,
    );
    let persisted_estimate_rows = estimate_store.persist_to_vault(vault)?;
    let estimate_write_seq = vault.latest_seq();
    let loaded_estimates = AssayStore::load_from_vault(vault)?;
    let loaded_panel = loaded_estimates
        .get(&cache_key, &AssaySubject::Panel)
        .ok_or_else(|| panel_assay_readback_missing(&cache_key, AssaySubject::Panel))?;
    let loaded_entropy = loaded_estimates
        .get(&cache_key, &AssaySubject::OutcomeEntropy)
        .ok_or_else(|| panel_assay_readback_missing(&cache_key, AssaySubject::OutcomeEntropy))?;
    validate_panel_sufficiency_bounds(&loaded_panel.estimate, &loaded_entropy.estimate)?;
    let slot_attribution =
        slot_attribution_from_loaded_rows(&loaded_estimates, &cache_key, &gate_slots)?;
    let sufficiency = panel_sufficiency_with_anchor_and_context(
        loaded_panel.estimate.ci_low,
        loaded_entropy.estimate.bits,
        &slot_attribution,
        &source.representative_anchor,
        DeficitRoutingContext {
            panel_id: structured_panel_id(vault, panel, &config),
            anchor: config.anchor.clone(),
            computed_at_seq: estimate_write_seq,
            observation_scope: Some(ObservationScope::new(
                config.corpus_shard.clone(),
                source.sample_count,
                source.sample_count,
            )?),
        },
    );
    let deficit_routes = structured_deficit_routes(&sufficiency, &gate_slots, &config.anchor);
    let lens_rows = lens_rows_from_loaded_rows(&loaded_estimates, &cache_key, &gate_slots, &plans)?;

    let sufficiency_write_seq = vault.latest_seq().saturating_add(1);
    let mut sufficiency_store = AssayStore::default();
    sufficiency_store.put_with_payload(
        cache_key.clone(),
        AssaySubject::Panel,
        loaded_panel.estimate.clone(),
        format!(
            "{STRUCTURED_PANEL_SUFFICIENCY_PROVENANCE} panel_sufficiency anchor={} estimate_seq={estimate_write_seq}",
            config.anchor.grounding_key()
        ),
        sufficiency_write_seq,
        panel_sufficiency_payload(
            &source,
            &config,
            &loaded_panel.estimate,
            &loaded_entropy.estimate,
            &sufficiency,
            &deficit_routes,
        )?,
    );
    let persisted_sufficiency_rows = sufficiency_store.persist_to_vault(vault)?;
    let sufficiency_write_seq = vault.latest_seq();
    let final_loaded = AssayStore::load_from_vault(vault)?;
    let final_panel = final_loaded
        .get(&cache_key, &AssaySubject::Panel)
        .ok_or_else(|| panel_assay_readback_missing(&cache_key, AssaySubject::Panel))?;
    let payload = final_panel.payload.as_ref().ok_or_else(|| {
        CalyxError::aster_corrupt_shard("structured panel sufficiency payload missing on readback")
    })?;
    let loaded_sufficiency = payload
        .get("sufficiency")
        .cloned()
        .ok_or_else(|| {
            CalyxError::aster_corrupt_shard(
                "structured panel sufficiency payload lacks sufficiency object",
            )
        })
        .and_then(|value| {
            serde_json::from_value::<PanelSufficiency>(value).map_err(|err| {
                CalyxError::aster_corrupt_shard(format!(
                    "decode structured panel sufficiency payload: {err}"
                ))
            })
        })?;
    if loaded_sufficiency != sufficiency {
        return Err(CalyxError::aster_corrupt_shard(
            "structured panel sufficiency payload readback differed from computed sufficiency",
        ));
    }

    Ok(StructuredPanelSufficiencyRun {
        cache_key,
        source_snapshot_seq: source.snapshot,
        estimate_write_seq,
        sufficiency_write_seq,
        sample_count: source.sample_count,
        outcome_summary: source.outcome.summary(),
        outcome_entropy: loaded_entropy.estimate.clone(),
        panel_estimate: final_panel.estimate.clone(),
        sufficiency: loaded_sufficiency,
        persisted_estimate_rows,
        persisted_sufficiency_rows,
        lens_rows,
        deficit_routes,
    })
}

pub fn measure_structured_panel_redundancy<C>(
    vault: &AsterVault<C>,
    panel: &Panel,
    config: StructuredPanelRedundancyConfig,
) -> Result<StructuredPanelRedundancyRun>
where
    C: Clock,
{
    config.validate()?;
    let gate_slots = non_retired_slots(panel)?;
    if gate_slots.len() < 2 {
        return Err(CalyxError::assay_insufficient_samples(
            "structured panel redundancy requires at least two non-retired panel slots",
        ));
    }
    let source = read_structured_assay_samples(vault, panel, &gate_slots, &config.assay)?;
    let plans = compute_lens_assay_plans(&gate_slots, &source, &config.assay)?;
    let slot_series = slot_scalar_series(&gate_slots, &source)?;
    let tc_clock = FixedClock::new(vault.latest_seq());
    let tc_result = total_correlation_with_config(&slot_series, &tc_clock, &config.tc_config())
        .map_err(|err| structured_panel_redundancy_error("compute total correlation", err))?;
    validate_non_provisional_tc(&tc_result)?;
    validate_tc_metrics(&tc_result)?;
    let redundancy_pairs = redundancy_pairs(&gate_slots, &source)?;
    let n_eff_report = stable_rank(&redundancy_matrix(&gate_slots, &redundancy_pairs)?);
    validate_neff_report(&n_eff_report, gate_slots.len())?;
    let slot_decisions = structured_redundancy_slot_decisions(
        &gate_slots,
        &plans,
        &redundancy_pairs,
        config.assay.thresholds,
    )?;
    let mut decision_counts = crate::panel_ops::PanelCapabilityGateDecisionCounts::default();
    for decision in &slot_decisions {
        record_decision(&mut decision_counts, decision.decision);
    }

    let cache_key = structured_redundancy_cache_key(vault, panel, &config);
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    let mut store = AssayStore::default();
    store.put_with_payload(
        cache_key.clone(),
        AssaySubject::EnsembleCard,
        tc_mi_estimate(&tc_result),
        format!(
            "{STRUCTURED_PANEL_REDUNDANCY_PROVENANCE} panel_redundancy anchor={} source_snapshot_seq={}",
            config.assay.anchor.grounding_key(),
            source.snapshot
        ),
        predicted_write_seq,
        panel_redundancy_payload(
            &source,
            &config,
            &tc_result,
            &n_eff_report,
            &redundancy_pairs,
            &slot_decisions,
            &decision_counts,
        )?,
    );
    let persisted_rows = store.persist_to_vault(vault)?;
    let redundancy_write_seq = vault.latest_seq();
    let loaded = AssayStore::load_from_vault(vault)?;
    let row = loaded
        .get(&cache_key, &AssaySubject::EnsembleCard)
        .ok_or_else(|| panel_assay_readback_missing(&cache_key, AssaySubject::EnsembleCard))?;
    if row.estimate != tc_mi_estimate(&tc_result) {
        return Err(CalyxError::aster_corrupt_shard(
            "structured panel redundancy estimate readback differed from computed total correlation",
        ));
    }
    let payload = row.payload.as_ref().ok_or_else(|| {
        CalyxError::aster_corrupt_shard("structured panel redundancy payload missing on readback")
    })?;
    let loaded_tc = payload
        .get("tc_result")
        .cloned()
        .ok_or_else(|| {
            CalyxError::aster_corrupt_shard("structured panel redundancy payload lacks tc_result")
        })
        .and_then(|value| {
            serde_json::from_value::<TCResult>(value).map_err(|err| {
                CalyxError::aster_corrupt_shard(format!(
                    "decode structured panel redundancy tc_result payload: {err}"
                ))
            })
        })?;
    if loaded_tc != tc_result {
        return Err(CalyxError::aster_corrupt_shard(
            "structured panel redundancy tc_result payload readback differed from computed TC",
        ));
    }

    Ok(StructuredPanelRedundancyRun {
        cache_key,
        source_snapshot_seq: source.snapshot,
        redundancy_write_seq,
        sample_count: source.sample_count,
        slot_count: gate_slots.len(),
        tc_result: loaded_tc,
        n_eff_report,
        redundancy_pairs,
        slot_decisions,
        decision_counts,
        persisted_rows,
    })
}

#[derive(Clone)]
struct LensAssayPlan {
    slot: Slot,
    estimate: MiEstimate,
    max_pairwise_corr: f32,
    spread: SpreadMetrics,
    separation: SeparationMetrics,
    low_spread: bool,
}

struct StructuredAssaySamples {
    snapshot: u64,
    sample_count: usize,
    representative_anchor: Anchor,
    outcome: OutcomeSamples,
    slot_samples: BTreeMap<SlotId, Vec<Vec<f32>>>,
}

enum OutcomeSamples {
    Discrete {
        labels: Vec<usize>,
        classes: Vec<String>,
    },
    Continuous {
        values: Vec<Vec<f32>>,
        value_dim: usize,
    },
}

enum AnchorMeasurement {
    Discrete(String),
    Continuous(Vec<f32>),
}

fn compute_lens_assay_plans(
    gate_slots: &[Slot],
    source: &StructuredAssaySamples,
    config: &StructuredPanelAssayConfig,
) -> Result<Vec<LensAssayPlan>> {
    let mut signatures = BTreeMap::new();
    for slot in gate_slots {
        let samples = slot_samples(source, slot)?;
        signatures.insert(slot.slot_id, distance_signature(samples)?);
    }

    let mut plans = Vec::with_capacity(gate_slots.len());
    for slot in gate_slots {
        let samples = slot_samples(source, slot)?;
        let estimate = match &source.outcome {
            OutcomeSamples::Discrete { labels, .. } => ksg_mi_continuous_discrete_with_anchor(
                samples,
                labels,
                config.k,
                &source.representative_anchor,
            ),
            OutcomeSamples::Continuous { values, .. } => ksg_mi_continuous_with_anchor(
                samples,
                values,
                config.k,
                &source.representative_anchor,
            ),
        }
        .map_err(|err| structured_assay_slot_error(slot, "compute KSG MI", err))?;
        let spread = spread_metrics(samples)?;
        let separation = separation_metrics(samples, &source.outcome)?;
        let low_spread =
            spread.normalized_participation_ratio < 0.02 && spread.mean_pairwise_distance < 0.001;
        plans.push(LensAssayPlan {
            slot: slot.clone(),
            estimate,
            max_pairwise_corr: max_pairwise_corr(slot.slot_id, &signatures)?,
            spread,
            separation,
            low_spread,
        });
    }
    Ok(plans)
}

fn read_structured_assay_samples<C>(
    vault: &AsterVault<C>,
    panel: &Panel,
    gate_slots: &[Slot],
    config: &StructuredPanelAssayConfig,
) -> Result<StructuredAssaySamples>
where
    C: Clock,
{
    let snapshot = vault.latest_seq();
    let mut ids = Vec::new();
    for (_key, value) in vault.scan_cf_at(snapshot, ColumnFamily::Base)? {
        let base = decode_constellation_base(&value)?;
        if base.vault_id == vault.vault_id()
            && base.panel_version == panel.version
            && base.modality == Modality::Structured
        {
            ids.push(base.cx_id);
        }
    }
    ids.sort_by_key(CxId::to_string);
    if ids.is_empty() {
        return Err(CalyxError::assay_insufficient_samples(format!(
            "structured assay found no structured Base CF rows for vault {} panel_version {}",
            vault.vault_id(),
            panel.version
        )));
    }

    let mut slot_samples = gate_slots
        .iter()
        .map(|slot| (slot.slot_id, Vec::with_capacity(ids.len())))
        .collect::<BTreeMap<_, _>>();
    let mut measurements = Vec::with_capacity(ids.len());
    let mut representative_anchor = None;
    for id in ids {
        let cx = vault.get(id, snapshot)?;
        let anchor = target_anchor(&cx.anchors, &config.anchor, cx.cx_id)?;
        ensure_grounded_anchor(anchor, cx.cx_id)?;
        representative_anchor.get_or_insert_with(|| anchor.clone());
        measurements.push(anchor_measurement(&anchor.value)?);
        for slot in gate_slots {
            let vector = cx.slots.get(&slot.slot_id).ok_or_else(|| {
                CalyxError::stale_derived(format!(
                    "structured assay Base row {} references panel slot {} but hydrated slot CF is missing",
                    cx.cx_id, slot.slot_id
                ))
            })?;
            let sample = dense_projection(vector).map_err(|err| {
                structured_assay_slot_error(slot, &format!("read vector for {}", cx.cx_id), err)
            })?;
            let samples = slot_samples.get_mut(&slot.slot_id).ok_or_else(|| {
                structured_assay_slot_error(
                    slot,
                    "collect samples",
                    CalyxError::stale_derived(format!(
                        "structured assay sample map missing initialized slot {}",
                        slot.slot_id
                    )),
                )
            })?;
            samples.push(sample);
        }
    }
    let sample_count = measurements.len();
    if sample_count < MIN_ASSAY_SAMPLES {
        return Err(CalyxError::assay_insufficient_samples(format!(
            "structured assay needs at least {MIN_ASSAY_SAMPLES} grounded rows for anchor {}; got {sample_count}",
            config.anchor.grounding_key()
        )));
    }
    let outcome = outcome_samples(measurements)?;
    let representative_anchor = representative_anchor.ok_or_else(|| {
        CalyxError::assay_insufficient_samples(format!(
            "structured assay failed to select representative anchor after reading {sample_count} rows for anchor {}",
            config.anchor.grounding_key()
        ))
    })?;
    Ok(StructuredAssaySamples {
        snapshot,
        sample_count,
        representative_anchor,
        outcome,
        slot_samples,
    })
}

fn non_retired_slots(panel: &Panel) -> Result<Vec<Slot>> {
    let slots = panel
        .slots
        .iter()
        .filter(|slot| slot.state != SlotState::Retired)
        .cloned()
        .collect::<Vec<_>>();
    if slots.is_empty() {
        return Err(CalyxError::registry_unavailable(
            "structured assay gate requires a non-retired panel slot",
        ));
    }
    Ok(slots)
}

fn target_anchor<'a>(anchors: &'a [Anchor], kind: &AnchorKind, cx_id: CxId) -> Result<&'a Anchor> {
    let matches = anchors
        .iter()
        .filter(|anchor| anchor.kind == *kind)
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [anchor] => Ok(anchor),
        [] => Err(CalyxError::assay_insufficient_samples(format!(
            "structured assay row {cx_id} has no grounded anchor {}",
            kind.grounding_key()
        ))),
        _ => Err(record_schema_error(format!(
            "structured assay row {cx_id} has duplicate anchors {}",
            kind.grounding_key()
        ))),
    }
}

fn ensure_grounded_anchor(anchor: &Anchor, cx_id: CxId) -> Result<()> {
    if anchor.source.trim().is_empty() {
        return Err(CalyxError::assay_insufficient_samples(format!(
            "structured assay row {cx_id} anchor {} has empty source",
            anchor.kind.grounding_key()
        )));
    }
    if !anchor.confidence.is_finite() || anchor.confidence <= 0.0 || anchor.confidence > 1.0 {
        return Err(CalyxError::assay_insufficient_samples(format!(
            "structured assay row {cx_id} anchor {} confidence {} is not grounded in (0,1]",
            anchor.kind.grounding_key(),
            anchor.confidence
        )));
    }
    Ok(())
}

fn anchor_measurement(value: &AnchorValue) -> Result<AnchorMeasurement> {
    Ok(match value {
        AnchorValue::Bool(value) => AnchorMeasurement::Discrete(value.to_string()),
        AnchorValue::Enum(value) | AnchorValue::Text(value) => {
            if value.trim().is_empty() {
                return Err(record_schema_error(
                    "structured assay discrete anchor value must be non-empty",
                ));
            }
            AnchorMeasurement::Discrete(value.clone())
        }
        AnchorValue::OneHot(values) => {
            if values.is_empty() || values.iter().any(|value| value.trim().is_empty()) {
                return Err(record_schema_error(
                    "structured assay one-hot anchor value must contain non-empty labels",
                ));
            }
            AnchorMeasurement::Discrete(values.join("\u{1f}"))
        }
        AnchorValue::Number(value) => {
            if !value.is_finite() {
                return Err(record_schema_error(
                    "structured assay numeric anchor value must be finite",
                ));
            }
            AnchorMeasurement::Continuous(vec![*value as f32])
        }
        AnchorValue::Vector(values) => {
            if values.is_empty() || values.iter().any(|value| !value.is_finite()) {
                return Err(record_schema_error(
                    "structured assay vector anchor value must be non-empty and finite",
                ));
            }
            AnchorMeasurement::Continuous(values.clone())
        }
    })
}

fn outcome_samples(measurements: Vec<AnchorMeasurement>) -> Result<OutcomeSamples> {
    let Some(first) = measurements.first() else {
        return Err(CalyxError::assay_insufficient_samples(
            "structured assay requires at least one outcome measurement",
        ));
    };
    match first {
        AnchorMeasurement::Discrete(_) => {
            let mut class_index = BTreeMap::<String, usize>::new();
            let mut labels = Vec::with_capacity(measurements.len());
            for measurement in measurements {
                let AnchorMeasurement::Discrete(label) = measurement else {
                    return Err(record_schema_error(
                        "structured assay anchor values mix discrete and continuous types",
                    ));
                };
                let next = class_index.len();
                let index = *class_index.entry(label).or_insert(next);
                labels.push(index);
            }
            if class_index.len() < 2 {
                return Err(CalyxError::assay_insufficient_samples(
                    "structured assay discrete anchor needs at least two observed classes",
                ));
            }
            let mut classes = vec![String::new(); class_index.len()];
            for (label, index) in class_index {
                classes[index] = label;
            }
            Ok(OutcomeSamples::Discrete { labels, classes })
        }
        AnchorMeasurement::Continuous(values) => {
            let value_dim = values.len();
            let mut rows = Vec::with_capacity(measurements.len());
            let mut distinct = BTreeSet::new();
            for measurement in measurements {
                let AnchorMeasurement::Continuous(values) = measurement else {
                    return Err(record_schema_error(
                        "structured assay anchor values mix continuous and discrete types",
                    ));
                };
                if values.len() != value_dim {
                    return Err(record_schema_error(
                        "structured assay continuous anchor vectors have inconsistent dimensions",
                    ));
                }
                distinct.insert(
                    values
                        .iter()
                        .map(|value| value.to_bits())
                        .collect::<Vec<_>>(),
                );
                rows.push(values);
            }
            if distinct.len() < 2 {
                return Err(CalyxError::assay_insufficient_samples(
                    "structured assay continuous anchor needs at least two observed values",
                ));
            }
            Ok(OutcomeSamples::Continuous {
                values: rows,
                value_dim,
            })
        }
    }
}

fn dense_projection(vector: &SlotVector) -> Result<Vec<f32>> {
    match vector {
        SlotVector::Dense { dim, data } => {
            if *dim as usize != data.len() || *dim == 0 {
                return Err(CalyxError::lens_dim_mismatch(
                    "structured assay dense vector dimension is invalid",
                ));
            }
            ensure_finite(data)?;
            Ok(data.clone())
        }
        SlotVector::Sparse { dim, entries } => {
            if *dim == 0 {
                return Err(CalyxError::lens_dim_mismatch(
                    "structured assay sparse vector dimension is zero",
                ));
            }
            let mut data = vec![0.0; *dim as usize];
            for entry in entries {
                if entry.idx >= *dim {
                    return Err(CalyxError::lens_dim_mismatch(format!(
                        "structured assay sparse entry {} outside dim {dim}",
                        entry.idx
                    )));
                }
                if !entry.val.is_finite() {
                    return Err(CalyxError::lens_numerical_invariant(
                        "structured assay sparse vector contains non-finite value",
                    ));
                }
                data[entry.idx as usize] = entry.val;
            }
            Ok(data)
        }
        SlotVector::Multi { token_dim, tokens } => {
            if *token_dim == 0 || tokens.is_empty() {
                return Err(CalyxError::lens_dim_mismatch(
                    "structured assay multi vector must have non-empty tokens",
                ));
            }
            let mut data = vec![0.0; *token_dim as usize];
            for token in tokens {
                if token.len() != *token_dim as usize {
                    return Err(CalyxError::lens_dim_mismatch(
                        "structured assay multi token dimension mismatch",
                    ));
                }
                ensure_finite(token)?;
                for (dst, src) in data.iter_mut().zip(token) {
                    *dst += *src;
                }
            }
            let scale = 1.0 / tokens.len() as f32;
            for value in &mut data {
                *value *= scale;
            }
            Ok(data)
        }
        SlotVector::Absent { reason } => Err(CalyxError::lens_unreachable(format!(
            "structured assay cannot measure absent slot vector: {reason:?}"
        ))),
    }
}

fn capability_card_from_loaded_row(
    registry: &Registry,
    plan: &LensAssayPlan,
    estimate: &MiEstimate,
    sample_count: usize,
    outcome: &OutcomeSamples,
) -> Result<CapabilityCard> {
    let health = registry
        .health(plan.slot.lens_id)
        .map_err(|err| structured_assay_slot_error(&plan.slot, "read lens health", err))?;
    let signal_kind = registry
        .lens_spec(plan.slot.lens_id)
        .map(signal_kind_from_spec)
        .unwrap_or(CapabilitySignalKind::Unknown);
    let differentiation = match outcome {
        OutcomeSamples::Discrete { classes, .. } => {
            if classes.len() >= 2 {
                Some(estimate.bits)
            } else {
                None
            }
        }
        OutcomeSamples::Continuous { .. } => Some(estimate.bits),
    };
    Ok(CapabilityCard {
        lens_id: plan.slot.lens_id,
        probe_count: sample_count,
        signal: Some(estimate.bits),
        signal_source: MetricSource::AssayStore,
        signal_kind,
        signal_reliability: None,
        proxy_signal: estimate.bits,
        differentiation,
        differentiation_source: MetricSource::AssayStore,
        proxy_differentiation: estimate.bits,
        spread: plan.spread,
        separation: plan.separation,
        cost: CostMetrics {
            total_ms: 0.0,
            ms_per_input: 0.0,
            vram_bytes: 0,
            ram_bytes: 0,
            batch_ceiling: sample_count.min(u32::MAX as usize) as u32,
        },
        coverage: CoverageMetrics {
            requested: sample_count,
            measured: sample_count,
            failed: 0,
            rate: 1.0,
        },
        health,
        low_spread: plan.low_spread,
    })
}

fn assay_payload(
    plan: &LensAssayPlan,
    source: &StructuredAssaySamples,
    config: &StructuredPanelAssayConfig,
) -> Result<serde_json::Value> {
    let mut payload = json!({
        "schema_version": STRUCTURED_ASSAY_SCHEMA_VERSION,
        "issue": 1392,
        "source": STRUCTURED_ASSAY_PROVENANCE,
        "source_snapshot_seq": source.snapshot,
        "sample_count": source.sample_count,
        "anchor_kind": config.anchor.grounding_key(),
        "slot_id": plan.slot.slot_id.to_string(),
        "slot_key": plan.slot.slot_key.key(),
        "lens_id": plan.slot.lens_id.to_string(),
        "max_pairwise_corr": plan.max_pairwise_corr,
    });
    payload["outcome"] = serde_json::to_value(source.outcome.summary()).map_err(|err| {
        structured_assay_slot_error(
            &plan.slot,
            "serialize outcome summary",
            record_schema_error(format!(
                "structured assay failed to serialize outcome summary: {err}"
            )),
        )
    })?;
    Ok(payload)
}

fn outcome_entropy_estimate(source: &StructuredAssaySamples) -> Result<MiEstimate> {
    let OutcomeSamples::Discrete { labels, .. } = &source.outcome else {
        return Err(record_schema_error(
            "structured panel sufficiency cannot compute finite H(anchor) for continuous anchors",
        ));
    };
    Ok(MiEstimate::point(
        discrete_entropy_bits(labels),
        source.sample_count,
        EstimatorKind::OutcomeEntropy,
        trust_for_anchor(Some(&source.representative_anchor)),
    ))
}

fn outcome_entropy_payload(
    source: &StructuredAssaySamples,
    config: &StructuredPanelAssayConfig,
) -> Result<serde_json::Value> {
    Ok(json!({
        "schema_version": STRUCTURED_PANEL_SUFFICIENCY_SCHEMA_VERSION,
        "issue": 1393,
        "source": STRUCTURED_PANEL_SUFFICIENCY_PROVENANCE,
        "source_snapshot_seq": source.snapshot,
        "sample_count": source.sample_count,
        "anchor_kind": config.anchor.grounding_key(),
        "outcome": serde_json::to_value(source.outcome.summary()).map_err(|err| {
            record_schema_error(format!(
                "structured panel sufficiency failed to serialize outcome summary: {err}"
            ))
        })?,
    }))
}

fn panel_estimate_payload(
    source: &StructuredAssaySamples,
    config: &StructuredPanelAssayConfig,
    sufficiency_basis_bits: f32,
) -> Result<serde_json::Value> {
    Ok(json!({
        "schema_version": STRUCTURED_PANEL_SUFFICIENCY_SCHEMA_VERSION,
        "issue": 1393,
        "source": STRUCTURED_PANEL_SUFFICIENCY_PROVENANCE,
        "phase": "panel_estimate",
        "source_snapshot_seq": source.snapshot,
        "sample_count": source.sample_count,
        "anchor_kind": config.anchor.grounding_key(),
        "sufficiency_basis_bits": sufficiency_basis_bits,
        "outcome": serde_json::to_value(source.outcome.summary()).map_err(|err| {
            record_schema_error(format!(
                "structured panel sufficiency failed to serialize panel outcome summary: {err}"
            ))
        })?,
    }))
}

fn panel_sufficiency_payload(
    source: &StructuredAssaySamples,
    config: &StructuredPanelAssayConfig,
    panel_estimate: &MiEstimate,
    outcome_entropy: &MiEstimate,
    sufficiency: &PanelSufficiency,
    deficit_routes: &[StructuredDeficitRoute],
) -> Result<serde_json::Value> {
    Ok(json!({
        "schema_version": STRUCTURED_PANEL_SUFFICIENCY_SCHEMA_VERSION,
        "issue": 1393,
        "source": STRUCTURED_PANEL_SUFFICIENCY_PROVENANCE,
        "phase": "panel_sufficiency",
        "source_snapshot_seq": source.snapshot,
        "sample_count": source.sample_count,
        "anchor_kind": config.anchor.grounding_key(),
        "panel_estimate": panel_estimate,
        "outcome_entropy": outcome_entropy,
        "sufficiency": sufficiency,
        "deficit_routes": deficit_routes,
        "outcome": serde_json::to_value(source.outcome.summary()).map_err(|err| {
            record_schema_error(format!(
                "structured panel sufficiency failed to serialize final outcome summary: {err}"
            ))
        })?,
    }))
}

fn panel_redundancy_payload(
    source: &StructuredAssaySamples,
    config: &StructuredPanelRedundancyConfig,
    tc_result: &TCResult,
    n_eff_report: &NeffReport,
    redundancy_pairs: &[StructuredRedundancyPair],
    slot_decisions: &[StructuredRedundancySlotDecision],
    decision_counts: &crate::panel_ops::PanelCapabilityGateDecisionCounts,
) -> Result<serde_json::Value> {
    Ok(json!({
        "schema_version": STRUCTURED_PANEL_REDUNDANCY_SCHEMA_VERSION,
        "issue": 1394,
        "source": STRUCTURED_PANEL_REDUNDANCY_PROVENANCE,
        "phase": "panel_redundancy",
        "source_snapshot_seq": source.snapshot,
        "sample_count": source.sample_count,
        "anchor_kind": config.assay.anchor.grounding_key(),
        "tc_config": {
            "k": config.assay.k,
            "bootstrap_resamples": config.tc_bootstrap_resamples,
        },
        "thresholds": config.assay.thresholds,
        "tc_result": tc_result,
        "n_eff_report": n_eff_report,
        "redundancy_pairs": redundancy_pairs,
        "slot_decisions": slot_decisions,
        "decision_counts": decision_counts,
        "outcome": serde_json::to_value(source.outcome.summary()).map_err(|err| {
            record_schema_error(format!(
                "structured panel redundancy failed to serialize outcome summary: {err}"
            ))
        })?,
    }))
}

fn slot_scalar_series(
    gate_slots: &[Slot],
    source: &StructuredAssaySamples,
) -> Result<Vec<Vec<f32>>> {
    let mut series = Vec::with_capacity(gate_slots.len());
    for slot in gate_slots {
        let samples = slot_samples(source, slot)?;
        ensure_rectangular(samples)?;
        let mut slot_series = Vec::with_capacity(samples.len());
        for row in samples {
            let value = row.iter().sum::<f32>() / row.len() as f32;
            if !value.is_finite() {
                return Err(structured_assay_slot_error(
                    slot,
                    "build total-correlation scalar series",
                    CalyxError::lens_numerical_invariant(
                        "structured panel redundancy scalar series contains non-finite value",
                    ),
                ));
            }
            slot_series.push(value);
        }
        series.push(slot_series);
    }
    Ok(series)
}

fn redundancy_pairs(
    gate_slots: &[Slot],
    source: &StructuredAssaySamples,
) -> Result<Vec<StructuredRedundancyPair>> {
    let mut signatures = BTreeMap::new();
    for slot in gate_slots {
        signatures.insert(
            slot.slot_id,
            distance_signature(slot_samples(source, slot)?)?,
        );
    }
    let mut pairs = Vec::new();
    for left in 0..gate_slots.len() {
        for right in (left + 1)..gate_slots.len() {
            let a = &gate_slots[left];
            let b = &gate_slots[right];
            let a_sig = signatures.get(&a.slot_id).ok_or_else(|| {
                structured_assay_slot_error(
                    a,
                    "read redundancy signature",
                    CalyxError::stale_derived("structured redundancy missing left signature"),
                )
            })?;
            let b_sig = signatures.get(&b.slot_id).ok_or_else(|| {
                structured_assay_slot_error(
                    b,
                    "read redundancy signature",
                    CalyxError::stale_derived("structured redundancy missing right signature"),
                )
            })?;
            pairs.push(StructuredRedundancyPair {
                a: a.slot_id,
                b: b.slot_id,
                a_key: a.slot_key.key().to_string(),
                b_key: b.slot_key.key().to_string(),
                corr: pearson_abs(a_sig, b_sig)?,
            });
        }
    }
    Ok(pairs)
}

fn redundancy_matrix(
    gate_slots: &[Slot],
    pairs: &[StructuredRedundancyPair],
) -> Result<Vec<Vec<f32>>> {
    let mut positions = BTreeMap::new();
    for (idx, slot) in gate_slots.iter().enumerate() {
        positions.insert(slot.slot_id, idx);
    }
    let mut matrix = vec![vec![0.0_f32; gate_slots.len()]; gate_slots.len()];
    for (idx, row) in matrix.iter_mut().enumerate() {
        row[idx] = 1.0;
    }
    for pair in pairs {
        validate_sufficiency_metric("redundancy pair corr", pair.corr)?;
        if pair.corr > 1.0 + SUFFICIENCY_METRIC_EPSILON {
            return Err(CalyxError {
                code: CALYX_STRUCTURED_ASSAY_INVALID_METRIC,
                message: format!(
                    "structured panel redundancy pair corr must be <= 1; got {:.6}",
                    pair.corr
                ),
                remediation: "recompute pairwise redundancy from finite structured slot signatures",
            });
        }
        let a = *positions.get(&pair.a).ok_or_else(|| {
            CalyxError::stale_derived("structured redundancy pair references unknown slot a")
        })?;
        let b = *positions.get(&pair.b).ok_or_else(|| {
            CalyxError::stale_derived("structured redundancy pair references unknown slot b")
        })?;
        matrix[a][b] = pair.corr;
        matrix[b][a] = pair.corr;
    }
    Ok(matrix)
}

fn structured_redundancy_slot_decisions(
    gate_slots: &[Slot],
    plans: &[LensAssayPlan],
    pairs: &[StructuredRedundancyPair],
    thresholds: CapabilityGateThresholds,
) -> Result<Vec<StructuredRedundancySlotDecision>> {
    let mut max_corr = BTreeMap::<SlotId, f32>::new();
    for slot in gate_slots {
        max_corr.insert(slot.slot_id, 0.0);
    }
    for pair in pairs {
        if let Some(value) = max_corr.get_mut(&pair.a) {
            *value = value.max(pair.corr);
        }
        if let Some(value) = max_corr.get_mut(&pair.b) {
            *value = value.max(pair.corr);
        }
    }
    let mut decisions = Vec::with_capacity(gate_slots.len());
    for slot in gate_slots {
        let plan = plans
            .iter()
            .find(|plan| plan.slot.slot_id == slot.slot_id)
            .ok_or_else(|| {
                structured_assay_slot_error(
                    slot,
                    "build redundancy decision",
                    CalyxError::stale_derived(
                        "structured panel redundancy missing lens assay plan",
                    ),
                )
            })?;
        let marginal_bits = plan.estimate.ci_low;
        validate_sufficiency_metric("redundancy marginal bits", marginal_bits)?;
        let slot_corr = max_corr.get(&slot.slot_id).copied().unwrap_or(0.0);
        let redundant = slot_corr > thresholds.max_pairwise_corr;
        let low_signal = marginal_bits < thresholds.min_signal_bits;
        let (decision, reason) = match (redundant, low_signal) {
            (true, true) => (
                CapabilityGateDecision::Retire,
                format!(
                    "redundant corr {:.6} > {:.6} and marginal_bits {:.6} < {:.6}",
                    slot_corr,
                    thresholds.max_pairwise_corr,
                    marginal_bits,
                    thresholds.min_signal_bits
                ),
            ),
            (true, false) => (
                CapabilityGateDecision::Park,
                format!(
                    "signal present but redundant corr {:.6} > {:.6}",
                    slot_corr, thresholds.max_pairwise_corr
                ),
            ),
            (false, true) => (
                CapabilityGateDecision::Park,
                format!(
                    "marginal_bits {:.6} < {:.6}; no redundancy retirement",
                    marginal_bits, thresholds.min_signal_bits
                ),
            ),
            (false, false) => (
                CapabilityGateDecision::Admit,
                format!(
                    "marginal_bits {:.6} >= {:.6} and corr {:.6} <= {:.6}",
                    marginal_bits,
                    thresholds.min_signal_bits,
                    slot_corr,
                    thresholds.max_pairwise_corr
                ),
            ),
        };
        decisions.push(StructuredRedundancySlotDecision {
            slot_id: slot.slot_id,
            slot_key: slot.slot_key.key().to_string(),
            lens_id: slot.lens_id,
            marginal_bits,
            max_pairwise_corr: slot_corr,
            decision,
            reason,
        });
    }
    Ok(decisions)
}

fn tc_mi_estimate(tc_result: &TCResult) -> MiEstimate {
    MiEstimate::new(
        tc_result.tc,
        tc_result.ci_95.0,
        tc_result.ci_95.1,
        tc_result.n_samples,
        EstimatorKind::TotalCorrelation,
        tc_result.trust,
    )
}

fn validate_non_provisional_tc(tc_result: &TCResult) -> Result<()> {
    if !tc_result.provisional && tc_result.error_code.is_none() {
        return Ok(());
    }
    Err(CalyxError {
        code: CALYX_TC_INSUFFICIENT_SAMPLES,
        message: format!(
            "structured panel redundancy total correlation underpowered for {} samples and {} slots",
            tc_result.n_samples, tc_result.slot_count
        ),
        remediation: "ingest enough grounded structured rows to satisfy total-correlation quorum before pruning redundancy",
    })
}

fn validate_tc_metrics(tc_result: &TCResult) -> Result<()> {
    for (name, value) in [
        ("tc", tc_result.tc),
        ("tc ci_low", tc_result.ci_95.0),
        ("tc ci_high", tc_result.ci_95.1),
        ("tc n_eff", tc_result.n_eff),
    ] {
        validate_sufficiency_metric(name, value)?;
    }
    validate_finite_metric("tc sum_marginal_entropy", tc_result.sum_marginal_entropy)?;
    validate_finite_metric("tc joint_entropy", tc_result.joint_entropy)?;
    if tc_result.ci_95.0 > tc_result.tc + SUFFICIENCY_METRIC_EPSILON
        || tc_result.ci_95.1 + SUFFICIENCY_METRIC_EPSILON < tc_result.tc
    {
        return Err(CalyxError {
            code: CALYX_STRUCTURED_ASSAY_INVALID_METRIC,
            message:
                "structured panel redundancy TC confidence interval must contain point estimate"
                    .to_string(),
            remediation: "recompute total correlation bootstrap confidence interval from the same slot sample matrix",
        });
    }
    if tc_result.n_eff < 1.0 - SUFFICIENCY_METRIC_EPSILON
        || tc_result.n_eff > tc_result.slot_count as f32 + SUFFICIENCY_METRIC_EPSILON
    {
        return Err(CalyxError {
            code: CALYX_STRUCTURED_ASSAY_INVALID_METRIC,
            message: format!(
                "structured panel redundancy n_eff {:.6} outside [1, {}]",
                tc_result.n_eff, tc_result.slot_count
            ),
            remediation: "recompute n_eff from non-negative total correlation and marginal entropy",
        });
    }
    Ok(())
}

fn validate_finite_metric(name: &'static str, value: f32) -> Result<()> {
    if value.is_finite() {
        return Ok(());
    }
    Err(CalyxError {
        code: CALYX_STRUCTURED_ASSAY_INVALID_METRIC,
        message: format!("structured panel metric {name} must be finite"),
        remediation: "recompute structured Assay metrics from grounded finite samples",
    })
}

fn validate_neff_report(report: &NeffReport, slot_count: usize) -> Result<()> {
    for (name, value) in [
        ("stable-rank n_eff", report.n_eff),
        ("stable-rank trace", report.trace),
        ("stable-rank frobenius_sq", report.frobenius_sq),
    ] {
        validate_sufficiency_metric(name, value)?;
    }
    if report.n_eff < 1.0 - SUFFICIENCY_METRIC_EPSILON
        || report.n_eff > slot_count as f32 + SUFFICIENCY_METRIC_EPSILON
    {
        return Err(CalyxError {
            code: CALYX_STRUCTURED_ASSAY_INVALID_METRIC,
            message: format!(
                "structured panel redundancy stable-rank n_eff {:.6} outside [1, {slot_count}]",
                report.n_eff
            ),
            remediation: "recompute stable rank from the symmetric slot redundancy matrix",
        });
    }
    Ok(())
}

fn structured_redundancy_cache_key<C>(
    vault: &AsterVault<C>,
    panel: &Panel,
    config: &StructuredPanelRedundancyConfig,
) -> AssayCacheKey
where
    C: Clock,
{
    AssayCacheKey::scoped(
        panel.version,
        format!("{}::panel_redundancy", config.assay.corpus_shard),
        vault.vault_id(),
        config.assay.anchor.clone(),
    )
}

fn concatenated_panel_samples(
    gate_slots: &[Slot],
    source: &StructuredAssaySamples,
) -> Result<Vec<Vec<f32>>> {
    let mut rows = Vec::with_capacity(source.sample_count);
    for sample_idx in 0..source.sample_count {
        let mut row = Vec::new();
        for slot in gate_slots {
            let samples = slot_samples(source, slot)?;
            if samples.len() != source.sample_count {
                return Err(structured_assay_slot_error(
                    slot,
                    "build panel sample",
                    CalyxError::stale_derived(format!(
                        "structured panel sample count mismatch: slot has {} samples, source has {}",
                        samples.len(),
                        source.sample_count
                    )),
                ));
            }
            row.extend_from_slice(&samples[sample_idx]);
        }
        rows.push(row);
    }
    ensure_rectangular(&rows)?;
    Ok(rows)
}

fn validate_panel_sufficiency_bounds(
    panel_estimate: &MiEstimate,
    outcome_entropy: &MiEstimate,
) -> Result<()> {
    for (name, value) in [
        ("panel bits", panel_estimate.bits),
        ("panel ci_low", panel_estimate.ci_low),
        ("panel ci_high", panel_estimate.ci_high),
        ("outcome entropy", outcome_entropy.bits),
    ] {
        validate_sufficiency_metric(name, value)?;
    }
    if panel_estimate.ci_low > outcome_entropy.bits + SUFFICIENCY_METRIC_EPSILON {
        return Err(CalyxError {
            code: CALYX_STRUCTURED_ASSAY_INVALID_METRIC,
            message: format!(
                "structured panel sufficiency lower bound violates DPI: I_low={:.6} > H(anchor)={:.6}",
                panel_estimate.ci_low, outcome_entropy.bits
            ),
            remediation: "recompute Assay panel MI and outcome entropy from the same grounded discrete anchor sample",
        });
    }
    Ok(())
}

fn validate_sufficiency_metric(name: &'static str, value: f32) -> Result<()> {
    if value.is_finite() && value >= -SUFFICIENCY_METRIC_EPSILON {
        return Ok(());
    }
    Err(CalyxError {
        code: CALYX_STRUCTURED_ASSAY_INVALID_METRIC,
        message: format!("structured panel sufficiency {name} must be finite and non-negative"),
        remediation: "recompute structured Assay sufficiency metrics from grounded finite samples",
    })
}

fn slot_attribution_from_loaded_rows(
    loaded: &AssayStore,
    cache_key: &AssayCacheKey,
    gate_slots: &[Slot],
) -> Result<Vec<SlotAttribution>> {
    let mut slot_bits = Vec::with_capacity(gate_slots.len());
    for slot in gate_slots {
        let row = loaded
            .get(cache_key, &AssaySubject::Lens { slot: slot.slot_id })
            .ok_or_else(|| assay_readback_missing(slot, cache_key))?;
        validate_sufficiency_metric("slot marginal bits", row.estimate.ci_low)?;
        slot_bits.push((slot.slot_id, row.estimate.ci_low));
    }
    Ok(per_sensor_attribution(&slot_bits, MIN_SIGNAL_BITS))
}

fn lens_rows_from_loaded_rows(
    loaded: &AssayStore,
    cache_key: &AssayCacheKey,
    gate_slots: &[Slot],
    plans: &[LensAssayPlan],
) -> Result<Vec<StructuredLensAssayRow>> {
    let mut rows = Vec::with_capacity(gate_slots.len());
    for slot in gate_slots {
        let row = loaded
            .get(cache_key, &AssaySubject::Lens { slot: slot.slot_id })
            .ok_or_else(|| assay_readback_missing(slot, cache_key))?;
        let plan = plans
            .iter()
            .find(|plan| plan.slot.slot_id == slot.slot_id)
            .ok_or_else(|| {
                structured_assay_slot_error(
                    slot,
                    "load lens row",
                    CalyxError::stale_derived("structured panel missing lens assay plan"),
                )
            })?;
        rows.push(StructuredLensAssayRow {
            slot_id: slot.slot_id,
            slot_key: slot.slot_key.key().to_string(),
            lens_id: slot.lens_id,
            estimate: row.estimate.clone(),
            max_pairwise_corr: plan.max_pairwise_corr,
        });
    }
    Ok(rows)
}

fn structured_deficit_routes(
    sufficiency: &PanelSufficiency,
    gate_slots: &[Slot],
    anchor: &AnchorKind,
) -> Vec<StructuredDeficitRoute> {
    sufficiency
        .deficits
        .iter()
        .map(|deficit| {
            let slot = deficit
                .slot
                .and_then(|slot_id| gate_slots.iter().find(|slot| slot.slot_id == slot_id));
            StructuredDeficitRoute {
                anchor_id: anchor.grounding_key().to_string(),
                slot_id: deficit.slot,
                slot_key: slot.map(|slot| slot.slot_key.key().to_string()),
                lens_id: slot.map(|slot| slot.lens_id),
                modality: slot.map(|slot| slot.modality),
                deficit_bits: deficit.deficit_bits,
                suggested_action: deficit.suggested_action.clone(),
                reason: deficit.reason.clone(),
                propose_lens_ready: deficit.suggested_action == DeficitSuggestedAction::ProposeLens
                    && slot.is_some(),
            }
        })
        .collect()
}

fn structured_panel_id<C>(
    vault: &AsterVault<C>,
    panel: &Panel,
    config: &StructuredPanelAssayConfig,
) -> String
where
    C: Clock,
{
    format!(
        "structured:{}:{}:{}",
        vault.vault_id(),
        panel.version,
        config.corpus_shard
    )
}

fn slot_samples<'a>(source: &'a StructuredAssaySamples, slot: &Slot) -> Result<&'a [Vec<f32>]> {
    source
        .slot_samples
        .get(&slot.slot_id)
        .map(Vec::as_slice)
        .ok_or_else(|| {
            CalyxError::stale_derived(format!(
                "structured assay missing samples for slot {}",
                slot.slot_id
            ))
        })
}

fn spread_metrics(samples: &[Vec<f32>]) -> Result<SpreadMetrics> {
    ensure_rectangular(samples)?;
    let dim = samples[0].len();
    let mean = mean_vector(samples, dim);
    let mut variances = vec![0.0_f32; dim];
    for row in samples {
        for (idx, value) in row.iter().enumerate() {
            let delta = *value - mean[idx];
            variances[idx] += delta * delta;
        }
    }
    let inv_n = 1.0 / samples.len() as f32;
    for value in &mut variances {
        *value *= inv_n;
    }
    let total_variance = variances.iter().sum::<f32>();
    let variance_square_sum = variances.iter().map(|value| value * value).sum::<f32>();
    let max_variance = variances.iter().copied().fold(0.0_f32, f32::max);
    let participation_ratio = if variance_square_sum <= f32::EPSILON {
        0.0
    } else {
        (total_variance * total_variance) / variance_square_sum
    };
    let stable_rank = if max_variance <= f32::EPSILON {
        0.0
    } else {
        total_variance / max_variance
    };
    let mean_pairwise_distance = mean_pairwise_distance(samples)?;
    Ok(SpreadMetrics {
        participation_ratio,
        normalized_participation_ratio: participation_ratio / dim as f32,
        stable_rank,
        total_variance,
        mean_pairwise_distance,
    })
}

fn separation_metrics(samples: &[Vec<f32>], outcome: &OutcomeSamples) -> Result<SeparationMetrics> {
    let mean_pairwise_distance = mean_pairwise_distance(samples)?;
    let OutcomeSamples::Discrete { labels, .. } = outcome else {
        return Ok(SeparationMetrics {
            score: mean_pairwise_distance,
            silhouette: 0.0,
            mean_pairwise_distance,
            labeled_groups: 0,
            used_labels: false,
        });
    };
    let groups = label_groups(labels);
    let used_labels = groups.len() >= 2;
    let silhouette = if used_labels {
        silhouette_score(samples, &groups)?
    } else {
        0.0
    };
    Ok(SeparationMetrics {
        score: if used_labels {
            silhouette
        } else {
            mean_pairwise_distance
        },
        silhouette,
        mean_pairwise_distance,
        labeled_groups: groups.len(),
        used_labels,
    })
}

fn distance_signature(samples: &[Vec<f32>]) -> Result<Vec<f32>> {
    ensure_rectangular(samples)?;
    if samples.len() < 3 {
        return Err(CalyxError::assay_insufficient_samples(
            "structured assay correlation requires at least three samples",
        ));
    }
    let mut signature = Vec::new();
    for left in 0..samples.len() {
        for right in (left + 1)..samples.len() {
            signature.push(euclidean(&samples[left], &samples[right])?);
        }
    }
    Ok(signature)
}

fn max_pairwise_corr(candidate: SlotId, signatures: &BTreeMap<SlotId, Vec<f32>>) -> Result<f32> {
    let candidate_signature = signatures.get(&candidate).ok_or_else(|| {
        CalyxError::stale_derived(format!(
            "structured assay missing correlation signature for slot {candidate}"
        ))
    })?;
    let mut max_corr = 0.0_f32;
    for (slot, signature) in signatures {
        if *slot == candidate {
            continue;
        }
        max_corr = max_corr.max(pearson_abs(candidate_signature, signature)?);
    }
    Ok(max_corr)
}

fn pearson_abs(left: &[f32], right: &[f32]) -> Result<f32> {
    if left.len() != right.len() || left.is_empty() {
        return Err(CalyxError::assay_insufficient_samples(
            "structured assay correlation signatures are not comparable",
        ));
    }
    let left_mean = mean(left);
    let right_mean = mean(right);
    let mut covariance = 0.0_f32;
    let mut left_ss = 0.0_f32;
    let mut right_ss = 0.0_f32;
    for (left_value, right_value) in left.iter().zip(right) {
        if !left_value.is_finite() || !right_value.is_finite() {
            return Err(CalyxError::lens_numerical_invariant(
                "structured assay correlation signature contains non-finite value",
            ));
        }
        let left_delta = *left_value - left_mean;
        let right_delta = *right_value - right_mean;
        covariance += left_delta * right_delta;
        left_ss += left_delta * left_delta;
        right_ss += right_delta * right_delta;
    }
    let denom = (left_ss * right_ss).sqrt();
    if denom <= f32::EPSILON {
        return Ok(0.0);
    }
    Ok((covariance / denom).abs().clamp(0.0, 1.0))
}

fn label_groups(labels: &[usize]) -> BTreeMap<usize, Vec<usize>> {
    let mut groups = BTreeMap::new();
    for (index, label) in labels.iter().enumerate() {
        groups.entry(*label).or_insert_with(Vec::new).push(index);
    }
    groups
}

fn silhouette_score(samples: &[Vec<f32>], groups: &BTreeMap<usize, Vec<usize>>) -> Result<f32> {
    let mut sum = 0.0_f32;
    let mut count = 0_usize;
    for (idx, label) in labels_by_index(groups, samples.len()).iter().enumerate() {
        let Some(same) = groups.get(label) else {
            continue;
        };
        let a = mean_distance_to_group(idx, samples, same, true)?;
        let mut b = f32::INFINITY;
        for (other_label, group) in groups {
            if other_label == label {
                continue;
            }
            b = b.min(mean_distance_to_group(idx, samples, group, false)?);
        }
        let denom = a.max(b);
        let score = if denom <= f32::EPSILON {
            0.0
        } else {
            (b - a) / denom
        };
        sum += score;
        count += 1;
    }
    Ok(if count == 0 { 0.0 } else { sum / count as f32 })
}

fn labels_by_index(groups: &BTreeMap<usize, Vec<usize>>, len: usize) -> Vec<usize> {
    let mut labels = vec![0; len];
    for (label, indexes) in groups {
        for index in indexes {
            labels[*index] = *label;
        }
    }
    labels
}

fn mean_distance_to_group(
    idx: usize,
    samples: &[Vec<f32>],
    group: &[usize],
    skip_self: bool,
) -> Result<f32> {
    let mut sum = 0.0_f32;
    let mut count = 0_usize;
    for &other in group {
        if skip_self && other == idx {
            continue;
        }
        sum += euclidean(&samples[idx], &samples[other])?;
        count += 1;
    }
    Ok(if count == 0 { 0.0 } else { sum / count as f32 })
}

fn mean_pairwise_distance(samples: &[Vec<f32>]) -> Result<f32> {
    if samples.len() < 2 {
        return Ok(0.0);
    }
    let mut sum = 0.0_f32;
    let mut count = 0_usize;
    for left in 0..samples.len() {
        for right in (left + 1)..samples.len() {
            sum += euclidean(&samples[left], &samples[right])?;
            count += 1;
        }
    }
    Ok(sum / count as f32)
}

fn mean_vector(samples: &[Vec<f32>], dim: usize) -> Vec<f32> {
    let mut mean = vec![0.0_f32; dim];
    for row in samples {
        for (dst, src) in mean.iter_mut().zip(row) {
            *dst += *src;
        }
    }
    let inv_n = 1.0 / samples.len() as f32;
    for value in &mut mean {
        *value *= inv_n;
    }
    mean
}

fn mean(values: &[f32]) -> f32 {
    values.iter().sum::<f32>() / values.len() as f32
}

fn euclidean(left: &[f32], right: &[f32]) -> Result<f32> {
    if left.len() != right.len() || left.is_empty() {
        return Err(CalyxError::lens_dim_mismatch(
            "structured assay vector dimensions are not comparable",
        ));
    }
    let mut sum = 0.0_f32;
    for (a, b) in left.iter().zip(right) {
        if !a.is_finite() || !b.is_finite() {
            return Err(CalyxError::lens_numerical_invariant(
                "structured assay vector contains non-finite value",
            ));
        }
        let delta = *a - *b;
        sum += delta * delta;
    }
    Ok(sum.sqrt())
}

fn ensure_rectangular(samples: &[Vec<f32>]) -> Result<()> {
    if samples.is_empty() {
        return Err(CalyxError::assay_insufficient_samples(
            "structured assay has no slot samples",
        ));
    }
    let dim = samples[0].len();
    if dim == 0 || samples.iter().any(|row| row.len() != dim) {
        return Err(CalyxError::lens_dim_mismatch(
            "structured assay slot vectors have inconsistent dimensions",
        ));
    }
    for row in samples {
        ensure_finite(row)?;
    }
    Ok(())
}

fn ensure_finite(values: &[f32]) -> Result<()> {
    if values.iter().all(|value| value.is_finite()) {
        return Ok(());
    }
    Err(CalyxError::lens_numerical_invariant(
        "structured assay vector contains non-finite value",
    ))
}

fn assay_readback_missing(slot: &Slot, cache_key: &AssayCacheKey) -> CalyxError {
    CalyxError::aster_corrupt_shard(format!(
        "structured assay persisted row missing on readback for slot {} key {} panel_version {} shard {}",
        slot.slot_id,
        slot.slot_key.key(),
        cache_key.panel_version,
        cache_key.corpus_shard
    ))
}

fn panel_assay_readback_missing(cache_key: &AssayCacheKey, subject: AssaySubject) -> CalyxError {
    CalyxError::aster_corrupt_shard(format!(
        "structured panel sufficiency persisted {subject:?} row missing on readback for panel_version {} shard {} anchor {}",
        cache_key.panel_version,
        cache_key.corpus_shard,
        cache_key.anchor.grounding_key()
    ))
}

fn structured_assay_slot_error(slot: &Slot, operation: &str, err: CalyxError) -> CalyxError {
    CalyxError {
        code: err.code,
        message: format!(
            "structured assay {operation} failed for slot {} key {} lens {} modality {:?}: {}",
            slot.slot_id,
            slot.slot_key.key(),
            slot.lens_id,
            slot.modality,
            err.message
        ),
        remediation: err.remediation,
    }
}

fn structured_panel_sufficiency_error(operation: &str, err: CalyxError) -> CalyxError {
    CalyxError {
        code: err.code,
        message: format!(
            "structured panel sufficiency {operation} failed: {}",
            err.message
        ),
        remediation: err.remediation,
    }
}

fn structured_panel_redundancy_error(operation: &str, err: CalyxError) -> CalyxError {
    CalyxError {
        code: err.code,
        message: format!(
            "structured panel redundancy {operation} failed: {}",
            err.message
        ),
        remediation: err.remediation,
    }
}

fn record_schema_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "provide a consistent grounded outcome schema for structured assay",
    }
}

fn record_decision(
    counts: &mut crate::panel_ops::PanelCapabilityGateDecisionCounts,
    decision: CapabilityGateDecision,
) {
    match decision {
        CapabilityGateDecision::Admit => counts.admit += 1,
        CapabilityGateDecision::Park => counts.park += 1,
        CapabilityGateDecision::Retire => counts.retire += 1,
    }
}

fn default_ksg_k() -> usize {
    3
}

fn default_tc_bootstrap_resamples() -> usize {
    DEFAULT_TC_BOOTSTRAP_RESAMPLES
}

impl OutcomeSamples {
    fn summary(&self) -> StructuredOutcomeSummary {
        match self {
            OutcomeSamples::Discrete { classes, .. } => StructuredOutcomeSummary {
                outcome_type: StructuredOutcomeType::Discrete,
                classes: classes.clone(),
                value_dim: 0,
            },
            OutcomeSamples::Continuous { value_dim, .. } => StructuredOutcomeSummary {
                outcome_type: StructuredOutcomeType::Continuous,
                classes: Vec::new(),
                value_dim: *value_dim,
            },
        }
    }
}
