use std::sync::Arc;

use calyx_aster::cf::{ColumnFamily, full_content_hash};
use calyx_aster::vault::AsterVault;
use calyx_core::{Clock, FixedClock, Result, Seq};
use calyx_ledger::{ActorId, EntryKind, SubjectId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    GoodhartState, GradientCandidate, GrowthSample, GrowthSummary, IntelligenceGradient,
    IntelligenceReport, JGeneratedPositiveCredit, JMetricSources, JObjectiveContext, JValue,
    JWeights, anneal_growth_key, anneal_report_key, encode_growth_row, intelligence_report,
};

use super::self_optimize_support::{
    action_labels, decode_structured_self_optimization, encode_report_row,
    encode_structured_self_optimization, finite_delta, growth_summary, invalid_config,
    ledger_payload, lowered_artifact, next_growth_seq, no_gain, read_growth_samples,
    structured_self_optimization_key, subject_hash, validate_available, validate_request,
    verify_readback,
};

pub const ANNEAL_SELF_OPTIMIZATION_TAG: &str = "anneal_self_optimization_v1";
pub const ANNEAL_SELF_OPTIMIZATION_SCHEMA: &str = "calyx.anneal.self_optimization.v1";
pub const ANNEAL_SELF_OPTIMIZATION_KEY_PREFIX: &[u8] = b"selfopt/v1/";
pub const CALYX_ANNEAL_SELF_OPTIMIZE_INVALID_CONFIG: &str =
    "CALYX_ANNEAL_SELF_OPTIMIZE_INVALID_CONFIG";
pub const CALYX_ANNEAL_SELF_OPTIMIZE_NO_GAIN: &str = "CALYX_ANNEAL_SELF_OPTIMIZE_NO_GAIN";
pub const CALYX_ANNEAL_SELF_OPTIMIZE_VERIFY_FAILED: &str =
    "CALYX_ANNEAL_SELF_OPTIMIZE_VERIFY_FAILED";

pub(super) const ISSUE: u64 = 1_411;
pub(super) const ACTOR: &str = "calyx-anneal-structured-self-optimize";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredPanelTuning {
    pub fusion_weights: Vec<f64>,
    pub quant_bits: u8,
    pub tau: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredPanelJMetrics {
    pub mutual_info_panel_anchor: f64,
    pub n_eff: f64,
    pub panel_sufficiency: f64,
    pub kernel_recall: f64,
    pub oracle_accuracy: f64,
    pub mistake_rate: f64,
    pub compression_yield: f64,
    pub coverage: f64,
    pub dpi_ceiling: f64,
    pub provisional_count: usize,
    pub generated_positive_credit: JGeneratedPositiveCredit,
    pub synthetic_recursion_credit_attempted: bool,
}

impl JMetricSources for StructuredPanelJMetrics {
    fn mutual_info_panel_anchor(&self) -> f64 {
        self.mutual_info_panel_anchor
    }

    fn n_eff(&self) -> f64 {
        self.n_eff
    }

    fn panel_sufficiency(&self, _domain: &str) -> f64 {
        self.panel_sufficiency
    }

    fn kernel_recall(&self) -> f64 {
        self.kernel_recall
    }

    fn oracle_accuracy(&self) -> f64 {
        self.oracle_accuracy
    }

    fn mistake_rate(&self) -> f64 {
        self.mistake_rate
    }

    fn compression_yield(&self) -> f64 {
        self.compression_yield
    }

    fn coverage(&self) -> f64 {
        self.coverage
    }

    fn dpi_ceiling(&self) -> f64 {
        self.dpi_ceiling
    }

    fn provisional_count(&self) -> usize {
        self.provisional_count
    }

    fn generated_positive_credit(&self) -> JGeneratedPositiveCredit {
        self.generated_positive_credit
    }

    fn synthetic_recursion_credit_attempted(&self) -> bool {
        self.synthetic_recursion_credit_attempted
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredPanelSelfOptimizeRequest {
    pub domain: String,
    pub panel_len: usize,
    pub weights: JWeights,
    pub before_config: StructuredPanelTuning,
    pub after_config: StructuredPanelTuning,
    pub before_metrics: StructuredPanelJMetrics,
    pub after_metrics: StructuredPanelJMetrics,
    pub candidate_actions: Vec<GradientCandidate>,
    pub goodhart_state: GoodhartState,
    pub n_queries_since_last: u64,
    pub max_growth_samples: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredSelfOptimizationRecord {
    pub schema: String,
    pub issue: u64,
    pub domain: String,
    pub source_snapshot_seq: Seq,
    pub written_at_seq: Seq,
    pub prior_config: StructuredPanelTuning,
    pub candidate_config: StructuredPanelTuning,
    pub j_before: JValue,
    pub j_after: JValue,
    pub delta_j: f64,
    pub report_before: IntelligenceReport,
    pub report_after: IntelligenceReport,
    pub growth_before: GrowthSample,
    pub growth_after: GrowthSample,
    pub growth_summary: GrowthSummary,
    pub gradient_snapshot: crate::GradientSnapshot,
    pub lowered_artifact: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredSelfOptimizationRun {
    pub key: Vec<u8>,
    pub source_snapshot_seq: Seq,
    pub write_seq: Seq,
    pub record: StructuredSelfOptimizationRecord,
    pub value_digest_hex: String,
}

pub fn materialize_structured_panel_self_optimization<C>(
    vault: &AsterVault<C>,
    request: StructuredPanelSelfOptimizeRequest,
    clock: &dyn Clock,
) -> Result<StructuredSelfOptimizationRun>
where
    C: Clock,
{
    validate_request(&request)?;
    let source_snapshot_seq = vault.latest_seq();
    let context = JObjectiveContext::new(request.domain.clone(), request.panel_len)
        .with_weights(request.weights)
        .with_goodhart_penalty(request.goodhart_state.p_goodhart);
    let j_before = crate::compute_j(&context, &request.before_metrics)?;
    let j_after = crate::compute_j(&context, &request.after_metrics)?;
    let delta_j = finite_delta(j_after.j - j_before.j)?;
    if delta_j <= 0.0 {
        return Err(no_gain(delta_j));
    }

    let before_ts = clock.now();
    let after_ts = before_ts.saturating_add(1);
    let before_clock = Arc::new(FixedClock::new(before_ts));
    let after_clock = Arc::new(FixedClock::new(after_ts));
    let before_gradient = IntelligenceGradient::new(j_before.clone(), before_clock.clone());
    let mut after_gradient = IntelligenceGradient::new(j_after.clone(), after_clock.clone());
    let refresh = after_gradient.refresh(request.candidate_actions.clone());
    if refresh.accepted == 0 {
        return Err(invalid_config(
            "structured self-optimization requires at least one accepted gradient candidate",
        ));
    }

    let report_before = intelligence_report(
        &context,
        &request.before_metrics,
        &before_gradient,
        &request.goodhart_state,
        None,
        before_clock.as_ref(),
    );
    let report_after = intelligence_report(
        &context,
        &request.after_metrics,
        &after_gradient,
        &request.goodhart_state,
        None,
        after_clock.as_ref(),
    );
    validate_available(&report_before, "before")?;
    validate_available(&report_after, "after")?;

    let existing_growth = read_growth_samples(vault, source_snapshot_seq)?;
    let next_growth_seq = next_growth_seq(&existing_growth);
    let previous_j = existing_growth.last().map(|(_, sample)| sample.j);
    let growth_before = GrowthSample {
        ts: before_ts,
        j: report_before.j,
        delta_j: previous_j.map_or(0.0, |last| report_before.j - last),
        n_queries_since_last: request.n_queries_since_last,
        actions_taken: vec!["baseline_before_structured_self_optimize".to_string()],
    };
    let action_labels = action_labels(&after_gradient.top_readback(8));
    let growth_after = GrowthSample {
        ts: after_ts,
        j: report_after.j,
        delta_j,
        n_queries_since_last: request.n_queries_since_last,
        actions_taken: action_labels,
    };
    let growth_summary = growth_summary(existing_growth, &growth_before, &growth_after);
    let predicted_write_seq = vault.latest_seq().saturating_add(1);
    let record = StructuredSelfOptimizationRecord {
        schema: ANNEAL_SELF_OPTIMIZATION_SCHEMA.to_string(),
        issue: ISSUE,
        domain: request.domain.clone(),
        source_snapshot_seq,
        written_at_seq: predicted_write_seq,
        prior_config: request.before_config,
        candidate_config: request.after_config,
        j_before,
        j_after,
        delta_j,
        report_before,
        report_after,
        growth_before,
        growth_after,
        growth_summary,
        gradient_snapshot: after_gradient.snapshot(8),
        lowered_artifact: lowered_artifact(&request.domain, &after_gradient),
    };
    let value = encode_structured_self_optimization(&record)?;
    let record = decode_structured_self_optimization(&value)?;
    let value = encode_structured_self_optimization(&record)?;
    let key = structured_self_optimization_key(after_ts, &request.domain, &record);
    let report_before_value = encode_report_row(&record.report_before)?;
    let report_after_value = encode_report_row(&record.report_after)?;
    let growth_before_value = encode_growth_row(next_growth_seq, &record.growth_before)?;
    let growth_after_value =
        encode_growth_row(next_growth_seq.saturating_add(1), &record.growth_after)?;
    let payload = ledger_payload(&key, &record, &value, &report_after_value, clock)?;
    let write_seq = vault.write_cf_batch_with_ledger_entry(
        [
            (ColumnFamily::AnnealOperators, key.clone(), value.clone()),
            (
                ColumnFamily::AnnealReport,
                anneal_report_key(record.report_before.ts),
                report_before_value,
            ),
            (
                ColumnFamily::AnnealReport,
                anneal_report_key(record.report_after.ts),
                report_after_value,
            ),
            (
                ColumnFamily::AnnealGrowth,
                anneal_growth_key(record.growth_before.ts, next_growth_seq),
                growth_before_value,
            ),
            (
                ColumnFamily::AnnealGrowth,
                anneal_growth_key(record.growth_after.ts, next_growth_seq.saturating_add(1)),
                growth_after_value,
            ),
        ],
        EntryKind::Anneal,
        SubjectId::Kernel(subject_hash(&key, &record).to_vec()),
        payload,
        ActorId::Service(ACTOR.to_string()),
    )?;
    vault.flush()?;
    verify_readback(vault, write_seq, &key, &record, next_growth_seq)?;
    Ok(StructuredSelfOptimizationRun {
        key,
        source_snapshot_seq,
        write_seq,
        record,
        value_digest_hex: hex32(&full_content_hash([value.as_slice()])),
    })
}

fn hex32(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
