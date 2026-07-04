use std::collections::BTreeMap;

use calyx_assay::stable_rank;
use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, LensId, Result, SlotId, SlotState, SlotVector,
};
use serde::{Deserialize, Serialize};

use crate::{
    MaterializedPanelTemplate, PanelTemplate, ProfileProbe, Registry, materialize_panel_template,
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LensCountMaximizerConfig {
    pub min_diverse_lenses: usize,
    pub max_pairwise_corr: f32,
}

impl Default for LensCountMaximizerConfig {
    fn default() -> Self {
        Self {
            min_diverse_lenses: 10,
            max_pairwise_corr: 0.6,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LensCountCandidateReport {
    pub slot_id: SlotId,
    pub slot_name: String,
    pub lens_id: LensId,
    pub admitted: bool,
    pub max_pairwise_corr: f32,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LensCountDdaReport {
    pub template_name: String,
    pub probe_count: usize,
    pub candidate_lenses: usize,
    pub admitted_lenses: usize,
    pub pruned_lenses: usize,
    pub dda_signals_per_input: usize,
    pub dda_signals_for_probe_count: usize,
    pub cross_term_upper_bound: usize,
    pub max_pairwise_corr: f32,
    pub n_eff: f32,
    pub n_eff_trace: f32,
    pub n_eff_frobenius_sq: f32,
    pub candidates: Vec<LensCountCandidateReport>,
}

#[derive(Clone)]
pub struct LensCountMaximizerOutput {
    pub materialized: MaterializedPanelTemplate,
    pub report: LensCountDdaReport,
}

pub fn maximize_structured_lens_count(
    template: &PanelTemplate,
    probes: &[ProfileProbe],
    created_at: u64,
    config: LensCountMaximizerConfig,
) -> Result<LensCountMaximizerOutput> {
    validate_config(config)?;
    let materialized = materialize_panel_template(template, created_at)?;
    let report = maximize_materialized_lens_count(&materialized, probes, config)?;
    Ok(LensCountMaximizerOutput {
        materialized,
        report,
    })
}

pub fn maximize_materialized_lens_count(
    materialized: &MaterializedPanelTemplate,
    probes: &[ProfileProbe],
    config: LensCountMaximizerConfig,
) -> Result<LensCountDdaReport> {
    validate_config(config)?;
    if probes.len() < 3 {
        return Err(CalyxError::assay_insufficient_samples(
            "lens-count maximizer requires at least three probes",
        ));
    }
    let mut signatures = BTreeMap::new();
    let mut admitted = Vec::<(SlotId, LensId, Vec<f32>)>::new();
    let mut candidates = Vec::new();
    for slot in materialized
        .panel
        .slots
        .iter()
        .filter(|slot| slot.state == SlotState::Active)
    {
        let signature = lens_signature(&materialized.registry, slot.lens_id, probes)?;
        let max_corr = admitted
            .iter()
            .map(|(_, _, other)| pearson_abs(&signature, other))
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .fold(0.0_f32, f32::max);
        let admitted_now = max_corr <= config.max_pairwise_corr;
        let reason = if admitted_now {
            signatures.insert(slot.slot_id, signature.clone());
            admitted.push((slot.slot_id, slot.lens_id, signature));
            "within pairwise correlation budget".to_string()
        } else {
            format!(
                "max_pairwise_corr {max_corr:.4} above {:.4}",
                config.max_pairwise_corr
            )
        };
        candidates.push(LensCountCandidateReport {
            slot_id: slot.slot_id,
            slot_name: slot.slot_key.key().to_string(),
            lens_id: slot.lens_id,
            admitted: admitted_now,
            max_pairwise_corr: max_corr,
            reason,
        });
    }
    if admitted.len() < config.min_diverse_lenses {
        return Err(CalyxError {
            code: CALYX_RECORD_SCHEMA_VIOLATION,
            message: format!(
                "lens-count maximizer admitted {} diverse lenses, below required {}",
                admitted.len(),
                config.min_diverse_lenses
            ),
            remediation: "add independent structured fields/lenses or lower the panel only after measured diversity passes",
        });
    }
    let correlation_matrix = correlation_matrix(&admitted)?;
    let n_eff = stable_rank(&correlation_matrix);
    let max_pairwise_corr = admitted_max_pairwise(&correlation_matrix);
    let admitted_lenses = admitted.len();
    let cross_term_upper_bound = cross_term_upper_bound(admitted_lenses);
    let dda_signals_per_input = admitted_lenses
        .saturating_add(cross_term_upper_bound)
        .saturating_add(1);
    let dda_signals_for_probe_count = probes.len().saturating_mul(dda_signals_per_input);
    Ok(LensCountDdaReport {
        template_name: materialized.template_name.clone(),
        probe_count: probes.len(),
        candidate_lenses: candidates.len(),
        admitted_lenses,
        pruned_lenses: candidates.len().saturating_sub(admitted_lenses),
        dda_signals_per_input,
        dda_signals_for_probe_count,
        cross_term_upper_bound,
        max_pairwise_corr,
        n_eff: n_eff.n_eff,
        n_eff_trace: n_eff.trace,
        n_eff_frobenius_sq: n_eff.frobenius_sq,
        candidates,
    })
}

fn validate_config(config: LensCountMaximizerConfig) -> Result<()> {
    if config.min_diverse_lenses == 0 {
        return Err(CalyxError::lens_frozen_violation(
            "lens-count maximizer requires at least one diverse lens",
        ));
    }
    if !config.max_pairwise_corr.is_finite() || !(0.0..=1.0).contains(&config.max_pairwise_corr) {
        return Err(CalyxError::assay_redundant(
            "lens-count maximizer max_pairwise_corr must be finite in [0, 1]",
        ));
    }
    Ok(())
}

fn lens_signature(
    registry: &Registry,
    lens_id: LensId,
    probes: &[ProfileProbe],
) -> Result<Vec<f32>> {
    let mut vectors = Vec::new();
    for probe in probes {
        let measured = registry.measure(lens_id, &probe.input)?;
        if let Some(vector) = dense_projection(&measured)? {
            vectors.push(vector);
        }
    }
    if vectors.len() < 3 {
        return Err(CalyxError::assay_insufficient_samples(
            "lens-count maximizer produced fewer than three comparable vectors",
        ));
    }
    ensure_same_dim(&vectors)?;
    let mut signature = Vec::new();
    for left in 0..vectors.len() {
        for right in (left + 1)..vectors.len() {
            signature.push(euclidean(&vectors[left], &vectors[right]));
        }
    }
    Ok(signature)
}

fn dense_projection(vector: &SlotVector) -> Result<Option<Vec<f32>>> {
    match vector {
        SlotVector::Dense { data, .. } => Ok(Some(data.clone())),
        SlotVector::Sparse { dim, entries } => {
            let mut data = vec![0.0; *dim as usize];
            for entry in entries {
                let Some(value) = data.get_mut(entry.idx as usize) else {
                    return Err(CalyxError::lens_dim_mismatch(format!(
                        "sparse entry {} outside dim {dim}",
                        entry.idx
                    )));
                };
                *value = entry.val;
            }
            Ok(Some(data))
        }
        SlotVector::Multi { token_dim, tokens } => {
            if tokens.is_empty() {
                return Ok(None);
            }
            let mut data = vec![0.0; *token_dim as usize];
            for token in tokens {
                if token.len() != *token_dim as usize {
                    return Err(CalyxError::lens_dim_mismatch(format!(
                        "multi token length {} != token_dim {token_dim}",
                        token.len()
                    )));
                }
                for (dst, src) in data.iter_mut().zip(token) {
                    *dst += *src;
                }
            }
            let scale = 1.0 / tokens.len() as f32;
            for value in &mut data {
                *value *= scale;
            }
            Ok(Some(data))
        }
        SlotVector::Absent { .. } => Ok(None),
    }
}

fn ensure_same_dim(vectors: &[Vec<f32>]) -> Result<()> {
    let dim = vectors[0].len();
    if dim == 0 || vectors.iter().any(|vector| vector.len() != dim) {
        return Err(CalyxError::lens_dim_mismatch(
            "lens-count maximizer vectors have inconsistent dimensions",
        ));
    }
    Ok(())
}

fn correlation_matrix(admitted: &[(SlotId, LensId, Vec<f32>)]) -> Result<Vec<Vec<f32>>> {
    let mut matrix = vec![vec![0.0; admitted.len()]; admitted.len()];
    for idx in 0..admitted.len() {
        matrix[idx][idx] = 1.0;
    }
    for left in 0..admitted.len() {
        for right in (left + 1)..admitted.len() {
            let corr = pearson_abs(&admitted[left].2, &admitted[right].2)?;
            matrix[left][right] = corr;
            matrix[right][left] = corr;
        }
    }
    Ok(matrix)
}

fn admitted_max_pairwise(matrix: &[Vec<f32>]) -> f32 {
    let mut max_corr = 0.0_f32;
    for left in 0..matrix.len() {
        for right in (left + 1)..matrix.len() {
            max_corr = max_corr.max(matrix[left][right]);
        }
    }
    max_corr
}

fn pearson_abs(left: &[f32], right: &[f32]) -> Result<f32> {
    if left.len() != right.len() || left.is_empty() {
        return Err(CalyxError::assay_insufficient_samples(
            "lens-count correlation signatures are not comparable",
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
                "lens-count correlation signature contains non-finite value",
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

fn mean(values: &[f32]) -> f32 {
    values.iter().sum::<f32>() / values.len() as f32
}

fn euclidean(left: &[f32], right: &[f32]) -> f32 {
    left.iter()
        .zip(right)
        .map(|(left, right)| {
            let delta = *left - *right;
            delta * delta
        })
        .sum::<f32>()
        .sqrt()
}

fn cross_term_upper_bound(n_lenses: usize) -> usize {
    n_lenses.saturating_mul(n_lenses.saturating_sub(1)) / 2
}
