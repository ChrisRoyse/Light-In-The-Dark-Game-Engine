use std::fs;

use litd_engine::{
    EngineError,
    math::{Fixed, FixedVec3},
    sim::{FixedTickSim, SimBodyId},
    sim_order::{SimOrder, SimOrderKind, SimOrderQueue, SimOrderSource},
    sim_replay::SimSnapshot,
};

use crate::{mcp_project_tools::read_litdworld_project, play::PlaySession};

use super::{
    DriveBotHarnessArgs, HarnessAssertion, HarnessAssertionCheck, HarnessAssertionKind,
    HarnessAssertionVerdict, HarnessBotDriveRecord, HarnessOracleCheck, HarnessOracleKind,
    HarnessOracleRunRecord, HarnessRunMode, HarnessRunRecord, HarnessRunRenderMode,
    HarnessRunUntilCondition, HarnessScreenshotDiffRecord, HarnessSnapshotBranchRecord,
    ScreenshotDiffHarnessArgs, mcp_harness_tools_store::sha256_hex,
    mcp_harness_tools_validation::invalid_harness,
};

pub(super) fn build_run_record(
    run_id: &str,
    project_path: &str,
    camera_rig: crate::play::PlayCameraRig,
    ticks: u64,
    until_condition: Option<&HarnessRunUntilCondition>,
) -> Result<HarnessRunRecord, EngineError> {
    let project = read_litdworld_project(project_path)?;
    let session = PlaySession::start(&project.document, camera_rig)?;
    let mut sim = session.build.snapshot.restore::<16>()?;
    let (report, run_mode, termination_reason) = if let Some(condition) = until_condition {
        let report = sim.run_until(ticks, |sim| until_condition_satisfied(condition, sim))?;
        if !until_condition_satisfied(condition, &sim) {
            return invalid_harness(
                "run.until_condition",
                format!(
                    "condition {} was not satisfied within {} ticks; final_tick={} final_state_hash={:016X}",
                    condition_label(condition),
                    ticks,
                    report.final_tick,
                    report.state_hash
                ),
            );
        }
        (
            report,
            HarnessRunMode::UntilCondition,
            "until_condition_satisfied".to_string(),
        )
    } else {
        (
            sim.run_ticks(ticks)?,
            HarnessRunMode::FixedTicks,
            "ticks_completed".to_string(),
        )
    };
    let final_snapshot = SimSnapshot::capture(&sim);
    Ok(HarnessRunRecord {
        run_id: run_id.to_string(),
        project_id: project.project_id,
        project_path: project_path.to_string(),
        camera_rig,
        run_mode,
        render_mode: HarnessRunRenderMode::HeadlessNoRender,
        until_condition: until_condition.cloned(),
        termination_reason,
        ticks_requested: ticks,
        start_tick: report.start_tick,
        final_tick: report.final_tick,
        steps: report.steps,
        bodies_updated: report.bodies_updated,
        initial_state_hash: session.build.snapshot.state_hash,
        final_state_hash: report.state_hash,
        spawned_bodies: session.build.spawned_bodies.len(),
        visible_instance_count: session.build.visible_instance_ids.len(),
        draw_batches: session.build.draw_batches,
        verdict: "passed".to_string(),
        initial_snapshot: session.build.snapshot,
        final_snapshot,
    })
}

fn until_condition_satisfied<const MAX_BODIES: usize>(
    condition: &HarnessRunUntilCondition,
    sim: &FixedTickSim<MAX_BODIES>,
) -> bool {
    match condition {
        HarnessRunUntilCondition::TickAtLeast { tick } => sim.tick() >= *tick,
        HarnessRunUntilCondition::BodyCountAtLeast { body_count } => {
            sim.body_count() >= *body_count
        }
        HarnessRunUntilCondition::StateHashEquals { state_hash } => sim.state_hash() == *state_hash,
    }
}

fn condition_label(condition: &HarnessRunUntilCondition) -> String {
    serde_json::to_string(condition).unwrap_or_else(|_| "unprintable_until_condition".to_string())
}

pub(super) fn build_snapshot_branch_record(
    run: &HarnessRunRecord,
    snapshot_id: &str,
    branch_id: &str,
    branch_ticks: u64,
) -> Result<HarnessSnapshotBranchRecord, EngineError> {
    let mut sim = run.final_snapshot.restore::<16>()?;
    let restored_hash = sim.state_hash();
    let report = sim.run_ticks(branch_ticks)?;
    Ok(HarnessSnapshotBranchRecord {
        snapshot_id: snapshot_id.to_string(),
        branch_id: branch_id.to_string(),
        source_run_id: run.run_id.clone(),
        restored_tick: run.final_snapshot.tick,
        restored_state_hash: restored_hash,
        branch_ticks,
        branch_final_tick: report.final_tick,
        branch_bodies_updated: report.bodies_updated,
        branch_final_state_hash: report.state_hash,
        branch_final_snapshot: SimSnapshot::capture(&sim),
    })
}

pub(super) fn build_assertion_verdict(
    verdict_id: &str,
    run: &HarnessRunRecord,
    assertions: &[HarnessAssertion],
) -> HarnessAssertionVerdict {
    let checks = assertions
        .iter()
        .map(|assertion| evaluate_assertion(assertion, run))
        .collect::<Vec<_>>();
    let passed_count = checks.iter().filter(|check| check.passed).count();
    let failed_count = checks.len() - passed_count;
    HarnessAssertionVerdict {
        verdict_id: verdict_id.to_string(),
        run_id: run.run_id.clone(),
        check_count: checks.len(),
        passed_count,
        failed_count,
        verdict: if failed_count == 0 {
            "passed"
        } else {
            "failed"
        }
        .to_string(),
        checks,
    }
}

pub(super) fn build_oracle_record(
    oracle_run_id: &str,
    run: &HarnessRunRecord,
    oracles: &[HarnessOracleKind],
) -> Result<HarnessOracleRunRecord, EngineError> {
    let mut checks = Vec::with_capacity(oracles.len());
    for oracle in oracles {
        checks.push(evaluate_oracle(*oracle, run)?);
    }
    let passed_count = checks.iter().filter(|check| check.passed).count();
    let failed_count = checks.len() - passed_count;
    Ok(HarnessOracleRunRecord {
        oracle_run_id: oracle_run_id.to_string(),
        run_id: run.run_id.clone(),
        check_count: checks.len(),
        passed_count,
        failed_count,
        verdict: if failed_count == 0 {
            "passed"
        } else {
            "failed"
        }
        .to_string(),
        checks,
    })
}

pub(super) fn build_bot_record(
    args: &DriveBotHarnessArgs,
    run: &HarnessRunRecord,
) -> Result<HarnessBotDriveRecord, EngineError> {
    let mut sim = run.final_snapshot.restore::<16>()?;
    let target_body_id = args
        .target_body_id
        .or_else(|| {
            run.final_snapshot
                .bodies
                .first()
                .map(|body| body.id.index())
        })
        .ok_or_else(|| {
            invalid_harness::<()>("bot.target", "run has no body to drive").unwrap_err()
        })?;
    let mut queue = SimOrderQueue::<8>::default();
    queue.enqueue(SimOrder::new(
        sim.tick() + 1,
        SimOrderSource::lowered_agent(1),
        1,
        SimBodyId::from_raw(target_body_id),
        SimOrderKind::SetVelocity(FixedVec3::new(
            Fixed::from_ratio(args.velocity_x_milli, 1000)?,
            Fixed::from_raw(0),
            Fixed::from_ratio(args.velocity_z_milli, 1000)?,
        )),
    ))?;
    let initial_hash = sim.state_hash();
    let report = queue.run_ticks(&mut sim, args.ticks)?;
    Ok(HarnessBotDriveRecord {
        bot_run_id: args.bot_run_id.clone(),
        run_id: run.run_id.clone(),
        bot_id: args.bot_id.clone(),
        target_body_id,
        ticks: args.ticks,
        order_count: queue.applied_total(),
        initial_state_hash: initial_hash,
        final_state_hash: report.state_hash,
        final_tick: report.final_tick,
        bodies_updated: report.bodies_updated,
    })
}

pub(super) fn build_screenshot_diff_record(
    args: &ScreenshotDiffHarnessArgs,
) -> Result<HarnessScreenshotDiffRecord, EngineError> {
    let baseline = fs::read(&args.baseline_path).map_err(|error| {
        invalid_harness::<()>("screenshot.baseline.read", error.to_string()).unwrap_err()
    })?;
    let candidate = fs::read(&args.candidate_path).map_err(|error| {
        invalid_harness::<()>("screenshot.candidate.read", error.to_string()).unwrap_err()
    })?;
    validate_png("baseline", &baseline)?;
    validate_png("candidate", &candidate)?;
    let changed = changed_bytes(&baseline, &candidate);
    Ok(HarnessScreenshotDiffRecord {
        diff_id: args.diff_id.clone(),
        baseline_path: args.baseline_path.clone(),
        candidate_path: args.candidate_path.clone(),
        baseline_sha256: sha256_hex(&baseline),
        candidate_sha256: sha256_hex(&candidate),
        baseline_bytes: baseline.len() as u64,
        candidate_bytes: candidate.len() as u64,
        changed_bytes: changed,
        max_changed_bytes: args.max_changed_bytes,
        verdict: if changed <= args.max_changed_bytes {
            "passed"
        } else {
            "failed"
        }
        .to_string(),
    })
}

fn evaluate_assertion(
    assertion: &HarnessAssertion,
    run: &HarnessRunRecord,
) -> HarnessAssertionCheck {
    let (actual, expected, passed) = match assertion.kind {
        HarnessAssertionKind::FinalTickEquals => {
            compare_u64(run.final_tick, assertion.expected_u64)
        }
        HarnessAssertionKind::FinalHashEquals => {
            compare_u64(run.final_state_hash, assertion.expected_u64)
        }
        HarnessAssertionKind::BodiesUpdatedAtLeast => {
            let min = assertion.min_u64.unwrap_or_default();
            (
                run.bodies_updated.to_string(),
                format!(">= {min}"),
                run.bodies_updated >= min,
            )
        }
        HarnessAssertionKind::SpawnedBodiesEquals => {
            compare_u64(run.spawned_bodies as u64, assertion.expected_u64)
        }
        HarnessAssertionKind::VerdictEquals => {
            let expected = assertion.expected_string.clone().unwrap_or_default();
            (
                run.verdict.clone(),
                expected.clone(),
                run.verdict == expected,
            )
        }
    };
    HarnessAssertionCheck {
        assertion_id: assertion.assertion_id.clone(),
        kind: assertion.kind,
        passed,
        expected,
        actual,
        reason: if passed {
            "matched persisted run state"
        } else {
            "actual value differed"
        }
        .to_string(),
    }
}

fn evaluate_oracle(
    oracle: HarnessOracleKind,
    run: &HarnessRunRecord,
) -> Result<HarnessOracleCheck, EngineError> {
    let check = match oracle {
        HarnessOracleKind::DeterministicReplay => {
            let mut sim = run.initial_snapshot.restore::<16>()?;
            let report = sim.run_ticks(run.steps)?;
            let passed = report.state_hash == run.final_state_hash;
            HarnessOracleCheck {
                oracle,
                passed,
                actual: format!("{:016X}", report.state_hash),
                reason: format!("expected final hash {:016X}", run.final_state_hash),
            }
        }
        HarnessOracleKind::PresentationNonEmpty => HarnessOracleCheck {
            oracle,
            passed: run.visible_instance_count > 0 && run.draw_batches > 0,
            actual: format!(
                "visible_instances={} draw_batches={}",
                run.visible_instance_count, run.draw_batches
            ),
            reason: "presentation had visible instances and draw batches".to_string(),
        },
        HarnessOracleKind::NoErrorVerdict => HarnessOracleCheck {
            oracle,
            passed: run.verdict == "passed",
            actual: run.verdict.clone(),
            reason: "run verdict was persisted as passed".to_string(),
        },
    };
    Ok(check)
}

fn compare_u64(actual: u64, expected: Option<u64>) -> (String, String, bool) {
    let expected = expected.unwrap_or_default();
    (actual.to_string(), expected.to_string(), actual == expected)
}

fn changed_bytes(left: &[u8], right: &[u8]) -> u64 {
    let common = left
        .iter()
        .zip(right.iter())
        .filter(|(a, b)| a != b)
        .count() as u64;
    common + left.len().abs_diff(right.len()) as u64
}

fn validate_png(label: &str, bytes: &[u8]) -> Result<(), EngineError> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if !bytes.starts_with(PNG_SIG) {
        return invalid_harness(format!("screenshot.{label}.format"), "file is not a PNG");
    }
    Ok(())
}
