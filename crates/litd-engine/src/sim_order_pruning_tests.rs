use crate::{
    math::FixedVec3,
    sim::{FixedTickSim, SimBodyId, SimBodyState, SimConfig},
    sim_order::{SimOrder, SimOrderKind, SimOrderQueue, SimOrderSource},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn v(x: i32, y: i32, z: i32) -> FixedVec3 {
    FixedVec3::from_i32s(x, y, z)
}

fn body_state_json(state: SimBodyState) -> Value {
    json!({
        "id": state.id.index(),
        "position_raw": [state.position.x.raw(), state.position.y.raw(), state.position.z.raw()],
        "velocity_raw": [state.velocity.x.raw(), state.velocity.y.raw(), state.velocity.z.raw()],
        "acceleration_raw": [
            state.acceleration.x.raw(),
            state.acceleration.y.raw(),
            state.acceleration.z.raw()
        ],
    })
}

fn queue_snapshot<const MAX_ORDERS: usize, const MAX_BODIES: usize>(
    label: &str,
    queue: &SimOrderQueue<MAX_ORDERS>,
    sim: &FixedTickSim<MAX_BODIES>,
    body: SimBodyId,
) -> Value {
    json!({
        "label": label,
        "tick": sim.tick(),
        "pending_orders": queue.pending_orders(),
        "pending_order_ticks": queue.pending_order_ticks(),
        "pending_order_fingerprints": queue.pending_order_fingerprints(),
        "applied_total": queue.applied_total(),
        "pruned_total": queue.pruned_total(),
        "state_hash": sim.state_hash(),
        "body": body_state_json(sim.body_state(body).unwrap()),
    })
}

fn issue1340_report_path() -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("fsv")
        .join("issue1340_sim_order_pruning");
    fs::create_dir_all(&dir).unwrap();
    dir.join("manual-fsv-report.json")
}

fn order(
    execute_tick: u64,
    source: SimOrderSource,
    sequence: u64,
    target: SimBodyId,
    kind: SimOrderKind,
) -> SimOrder {
    SimOrder::new(execute_tick, source, sequence, target, kind)
}

#[test]
fn issue1340_prunes_past_due_orders_without_changing_deterministic_state() {
    let config = SimConfig::new(64).unwrap();
    let mut sim = FixedTickSim::<1>::new(config, 1340).unwrap();
    let body = sim.spawn_body(v(0, 0, 0), v(0, 0, 0), v(0, 0, 0)).unwrap();
    sim.run_ticks(8).unwrap();
    let snapshot = [sim.body_state(body).unwrap()];
    let mut baseline =
        FixedTickSim::<1>::from_snapshot_parts(config, sim.tick(), 1, sim.rng_state(), &snapshot)
            .unwrap();
    let mut queue = SimOrderQueue::<4>::default();
    queue
        .enqueue(order(
            3,
            SimOrderSource::human(1),
            1,
            body,
            SimOrderKind::SetVelocity(v(999, 0, 0)),
        ))
        .unwrap();
    queue
        .enqueue(order(
            9,
            SimOrderSource::human(1),
            2,
            body,
            SimOrderKind::SetVelocity(v(64, 0, 0)),
        ))
        .unwrap();
    queue
        .enqueue(order(
            11,
            SimOrderSource::lowered_agent(7),
            1,
            body,
            SimOrderKind::AddVelocity(v(0, 64, 0)),
        ))
        .unwrap();

    let mut baseline_queue = SimOrderQueue::<4>::default();
    baseline_queue
        .enqueue(order(
            9,
            SimOrderSource::human(1),
            2,
            body,
            SimOrderKind::SetVelocity(v(64, 0, 0)),
        ))
        .unwrap();
    baseline_queue
        .enqueue(order(
            11,
            SimOrderSource::lowered_agent(7),
            1,
            body,
            SimOrderKind::AddVelocity(v(0, 64, 0)),
        ))
        .unwrap();

    let happy_before = queue_snapshot("happy_before", &queue, &sim, body);
    let first = queue.step(&mut sim).unwrap();
    let first_baseline = baseline_queue.step(&mut baseline).unwrap();
    let second = queue.step(&mut sim).unwrap();
    let second_baseline = baseline_queue.step(&mut baseline).unwrap();
    let third = queue.step(&mut sim).unwrap();
    let third_baseline = baseline_queue.step(&mut baseline).unwrap();
    let fourth = queue.step(&mut sim).unwrap();
    let fourth_baseline = baseline_queue.step(&mut baseline).unwrap();
    let happy_after = queue_snapshot("happy_after", &queue, &sim, body);

    assert_eq!(first.orders_pruned, 1);
    assert_eq!(first.orders_applied, first_baseline.orders_applied);
    assert_eq!(second.orders_applied, second_baseline.orders_applied);
    assert_eq!(third.orders_applied, third_baseline.orders_applied);
    assert_eq!(fourth.orders_applied, fourth_baseline.orders_applied);
    assert_eq!(queue.pending_orders(), 0);
    assert_eq!(queue.pruned_total(), 1);
    assert_eq!(queue.applied_total(), 2);
    assert_eq!(sim.state_hash(), baseline.state_hash());
    assert_eq!(sim.body_state(body), baseline.body_state(body));

    let (empty_before, empty_after, empty_pruned, empty_applied) = empty_queue_edge(config);
    let (future_before, future_after, future_pruned, future_applied) = all_future_edge(config);
    let (duplicate_before, duplicate_after, duplicate_pruned, duplicate_applied) =
        duplicate_execute_tick_edge(config);
    let (capacity_before, capacity_after, capacity_reclaimed, capacity_pruned, capacity_applied) =
        capacity_pressure_edge(config);

    let report = json!({
        "schema_version": 1,
        "issue": 1340,
        "status": "passed",
        "source_of_truth": "SimOrderQueue memory readback plus this physical JSON report",
        "happy_path": {
            "expected": {
                "past_due_orders_pruned": 1,
                "orders_applied": 2,
                "pending_orders_after": 0,
                "state_hash_matches_baseline_without_stale_order": true
            },
            "before": happy_before,
            "after": happy_after,
            "step_reports": [
                step_json(first),
                step_json(second),
                step_json(third),
                step_json(fourth)
            ],
            "baseline_final_state_hash": baseline.state_hash(),
            "actual_final_state_hash": sim.state_hash()
        },
        "edge_cases": {
            "empty_queue": {
                "before": empty_before,
                "after": empty_after,
                "orders_pruned": empty_pruned,
                "orders_applied": empty_applied
            },
            "all_future_orders": {
                "before": future_before,
                "after": future_after,
                "orders_pruned": future_pruned,
                "orders_applied": future_applied
            },
            "duplicate_execute_tick": {
                "before": duplicate_before,
                "after": duplicate_after,
                "orders_pruned": duplicate_pruned,
                "orders_applied": duplicate_applied
            },
            "max_capacity_past_due_pressure": {
                "before": capacity_before,
                "after": capacity_after,
                "reclaimed": capacity_reclaimed,
                "orders_pruned": capacity_pruned,
                "orders_applied": capacity_applied
            }
        }
    });
    let report_path = issue1340_report_path();
    fs::write(&report_path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    let report_readback = fs::read_to_string(&report_path).unwrap();
    let report_json: Value = serde_json::from_str(&report_readback).unwrap();
    assert_eq!(report_json["status"], "passed");
    assert_eq!(report_json["happy_path"]["after"]["pending_orders"], 0);
    assert_eq!(report_json["happy_path"]["after"]["pruned_total"], 1);
    assert_eq!(
        report_json["edge_cases"]["max_capacity_past_due_pressure"]["after"]["pending_orders"],
        0
    );
    println!(
        "ISSUE1340_FSV_REPORT_READBACK path={} bytes={} happy_hash={} capacity_pruned={}",
        report_path.display(),
        report_readback.len(),
        sim.state_hash(),
        capacity_pruned
    );
}

fn step_json(report: crate::sim_order::SimOrderStepReport) -> Value {
    json!({
        "tick": report.tick,
        "orders_pruned": report.orders_pruned,
        "orders_applied": report.orders_applied,
        "pending_orders": report.pending_orders,
        "state_hash": report.state_hash
    })
}

fn empty_queue_edge(config: SimConfig) -> (Value, Value, usize, usize) {
    let mut sim = FixedTickSim::<1>::new(config, 1341).unwrap();
    let body = sim.spawn_body(v(0, 0, 0), v(0, 0, 0), v(0, 0, 0)).unwrap();
    let mut queue = SimOrderQueue::<4>::default();
    let before = queue_snapshot("empty_before", &queue, &sim, body);
    let report = queue.step(&mut sim).unwrap();
    let after = queue_snapshot("empty_after", &queue, &sim, body);
    assert_eq!(report.orders_pruned, 0);
    assert_eq!(report.orders_applied, 0);
    assert_eq!(queue.pending_orders(), 0);
    (before, after, report.orders_pruned, report.orders_applied)
}

fn all_future_edge(config: SimConfig) -> (Value, Value, usize, usize) {
    let mut sim = FixedTickSim::<1>::new(config, 1342).unwrap();
    let body = sim.spawn_body(v(0, 0, 0), v(0, 0, 0), v(0, 0, 0)).unwrap();
    let mut queue = SimOrderQueue::<4>::default();
    queue
        .enqueue(order(
            8,
            SimOrderSource::human(1),
            1,
            body,
            SimOrderKind::SetVelocity(v(64, 0, 0)),
        ))
        .unwrap();
    let before = queue_snapshot("future_before", &queue, &sim, body);
    let report = queue.step(&mut sim).unwrap();
    let after = queue_snapshot("future_after", &queue, &sim, body);
    assert_eq!(report.orders_pruned, 0);
    assert_eq!(report.orders_applied, 0);
    assert_eq!(queue.pending_order_ticks(), vec![8]);
    (before, after, report.orders_pruned, report.orders_applied)
}

fn duplicate_execute_tick_edge(config: SimConfig) -> (Value, Value, usize, usize) {
    let mut sim = FixedTickSim::<1>::new(config, 1343).unwrap();
    let body = sim.spawn_body(v(0, 0, 0), v(0, 0, 0), v(0, 0, 0)).unwrap();
    let mut queue = SimOrderQueue::<4>::default();
    queue
        .enqueue(order(
            1,
            SimOrderSource::human(1),
            2,
            body,
            SimOrderKind::AddVelocity(v(0, 64, 0)),
        ))
        .unwrap();
    queue
        .enqueue(order(
            1,
            SimOrderSource::human(1),
            1,
            body,
            SimOrderKind::SetVelocity(v(64, 0, 0)),
        ))
        .unwrap();
    let before = queue_snapshot("duplicate_before", &queue, &sim, body);
    let report = queue.step(&mut sim).unwrap();
    let after = queue_snapshot("duplicate_after", &queue, &sim, body);
    assert_eq!(report.orders_pruned, 0);
    assert_eq!(report.orders_applied, 2);
    assert_eq!(queue.pending_orders(), 0);
    assert_eq!(sim.body_state(body).unwrap().velocity, v(64, 64, 0));
    (before, after, report.orders_pruned, report.orders_applied)
}

fn capacity_pressure_edge(config: SimConfig) -> (Value, Value, Value, usize, usize) {
    let mut sim = FixedTickSim::<1>::new(config, 1344).unwrap();
    let body = sim.spawn_body(v(0, 0, 0), v(0, 0, 0), v(0, 0, 0)).unwrap();
    sim.run_ticks(128).unwrap();
    let mut queue = SimOrderQueue::<8>::default();
    for sequence in 0..8 {
        queue
            .enqueue(order(
                sequence + 1,
                SimOrderSource::human(9),
                sequence,
                body,
                SimOrderKind::AddVelocity(v(1, 0, 0)),
            ))
            .unwrap();
    }
    let before = queue_snapshot("capacity_before", &queue, &sim, body);
    let report = queue.step(&mut sim).unwrap();
    let after = queue_snapshot("capacity_after", &queue, &sim, body);
    assert_eq!(report.orders_pruned, 8);
    assert_eq!(report.orders_applied, 0);
    assert_eq!(queue.pending_orders(), 0);
    queue
        .enqueue(order(
            130,
            SimOrderSource::human(9),
            99,
            body,
            SimOrderKind::SetVelocity(v(1, 0, 0)),
        ))
        .unwrap();
    let reclaimed = queue_snapshot("capacity_reclaimed", &queue, &sim, body);
    assert_eq!(queue.pending_order_ticks(), vec![130]);
    (
        before,
        after,
        reclaimed,
        report.orders_pruned,
        report.orders_applied,
    )
}
