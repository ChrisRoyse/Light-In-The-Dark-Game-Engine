//! Produce A37 multi-anchor admission cards through the REAL engine builder
//! (`build_engine_content_a37_admission_report`) over genuinely-differentiating
//! ensemble evidence. Nothing here hand-writes a gate-passed row: the builder
//! only emits `gate_passed` when every lens carries marginal signal above the
//! threshold across the target set, and the frozen identity is copied from the
//! measured roster. The diagnostic and mismatched variants exist to prove the
//! writer/consumer fail closed.

use calyx_assay::{EnsembleConfig, EnsembleLensInput, MIN_ASSAY_SAMPLES, ensemble_card};
use calyx_core::SlotId;
use litd_engine::calyx_content::{
    EngineContentA37AdmissionReport, EngineContentA37FrozenRoster, EngineContentA37InputReport,
    EngineContentA37MultiAnchorConfig, build_engine_content_a37_admission_report,
    frozen_roster_hash,
};

const TARGET_COUNT: usize = 2;

/// Builds a gate-passed admission bound to `roster` via the real reducer over
/// evidence where every lens is the sole discriminator for some sample band.
pub fn build_passing_admission(
    roster: &EngineContentA37FrozenRoster,
) -> Result<EngineContentA37AdmissionReport, Box<dyn std::error::Error>> {
    let inputs = differentiating_inputs(roster, None);
    let report = build_engine_content_a37_admission_report(
        &inputs,
        &EngineContentA37MultiAnchorConfig::default(),
        roster,
    )?;
    if !report.gate_passed || report.status != "gate_passed" {
        return Err(format!(
            "real builder did not gate-pass differentiating evidence: status={} passing={}/{} weakest={}",
            report.status, report.passing_lens_count, report.lens_count, report.weakest_lens
        )
        .into());
    }
    Ok(report)
}

/// Builds a self-consistent admission for a DIFFERENT roster identity (one lens
/// renamed + re-sealed). It passes the structural write gate but must be refused
/// by the consumer when validated against the measured roster.
pub fn build_mismatched_admission(
    measured: &EngineContentA37FrozenRoster,
) -> Result<
    (
        EngineContentA37FrozenRoster,
        EngineContentA37AdmissionReport,
    ),
    Box<dyn std::error::Error>,
> {
    let mut other = measured.clone();
    let last = other.lenses.len() - 1;
    other.lenses[last].name = "stale-colbert-roster".to_string();
    other.lenses[last].weights_sha256 = litd_hash::sha256_hex(b"weights:stale-colbert-roster");
    other.registry_roster_sha256 = frozen_roster_hash(&other.lenses);
    let inputs = differentiating_inputs(&other, None);
    let report = build_engine_content_a37_admission_report(
        &inputs,
        &EngineContentA37MultiAnchorConfig::default(),
        &other,
    )?;
    if !report.gate_passed {
        return Err("mismatched-roster admission unexpectedly failed the builder".into());
    }
    Ok((other, report))
}

/// Builds a diagnostic-only admission (one collapsed lens) that the WRITER must
/// refuse because it is not gate-passed.
pub fn build_diagnostic_admission(
    roster: &EngineContentA37FrozenRoster,
) -> Result<EngineContentA37AdmissionReport, Box<dyn std::error::Error>> {
    let inputs = differentiating_inputs(roster, Some(roster.lenses.len() / 2));
    let report = build_engine_content_a37_admission_report(
        &inputs,
        &EngineContentA37MultiAnchorConfig::default(),
        roster,
    )?;
    if report.gate_passed || report.status != "diagnostic_only" {
        return Err(format!(
            "collapsed-lens evidence unexpectedly gate-passed: status={}",
            report.status
        )
        .into());
    }
    Ok(report)
}

/// One input report per target framing. When `collapse` is set, that lens index
/// carries no signal so its marginal bits stay below the gate threshold.
fn differentiating_inputs(
    roster: &EngineContentA37FrozenRoster,
    collapse: Option<usize>,
) -> Vec<EngineContentA37InputReport> {
    (0..TARGET_COUNT)
        .map(|target| EngineContentA37InputReport {
            target_class: target,
            domain: format!("issue1479-admission-target-{target}"),
            source: format!("memory://issue1479-admission-target-{target}"),
            card: differentiating_card(roster, target, collapse),
        })
        .collect()
}

fn differentiating_card(
    roster: &EngineContentA37FrozenRoster,
    target: usize,
    collapse: Option<usize>,
) -> calyx_assay::EnsembleCard {
    let sample_count = MIN_ASSAY_SAMPLES * 6;
    let labels = (0..sample_count)
        .map(|idx| idx % 2 == 0)
        .collect::<Vec<_>>();
    let lens_count = roster.lenses.len();
    let lenses = roster
        .lenses
        .iter()
        .enumerate()
        .map(|(lens_idx, frozen)| {
            let vectors = labels
                .iter()
                .enumerate()
                .map(|(idx, positive)| {
                    let active =
                        Some(lens_idx) != collapse && ((idx / 2) + target) % lens_count == lens_idx;
                    let signal = if active && *positive {
                        8.0
                    } else if active {
                        -8.0
                    } else {
                        0.001
                    };
                    vec![signal, lens_idx as f32 * 0.01 + 0.001]
                })
                .collect();
            EnsembleLensInput::new(frozen.name.clone(), SlotId::new(frozen.slot), vectors)
        })
        .collect::<Vec<_>>();
    ensemble_card(
        &lenses,
        &labels,
        None,
        &EnsembleConfig {
            source: format!("issue1479-admission-target-{target}"),
            ..EnsembleConfig::default()
        },
    )
    .expect("ensemble card over differentiating evidence")
}
