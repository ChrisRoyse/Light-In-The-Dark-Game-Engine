use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    calyx_observability::{
        EngineCalyxObservabilityError, EngineCalyxObservabilityPolicy, EngineTelemetryEvent,
        EngineTelemetryEventKind, evaluate_calyx_observability, read_calyx_observability,
    },
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
};

#[test]
fn calyx_observability_alerts_on_seeded_anomalies() {
    let (database, vault_dir) = database("alerts");
    let stored =
        evaluate_calyx_observability(&database, "issue1124-alerts", policy(), &alert_events())
            .unwrap();
    let readback = read_calyx_observability(&database, "issue1124-alerts").unwrap();
    let codes = stored
        .observability
        .alerts
        .iter()
        .map(|alert| alert.code.as_str())
        .collect::<Vec<_>>();

    assert_eq!(
        readback.observability.observability_fingerprint,
        stored.observability.observability_fingerprint
    );
    assert_eq!(stored.observability.event_count, 10);
    assert_eq!(stored.observability.alert_count, 7);
    assert!(codes.contains(&"LITD-CALYX-ALERT-LATENCY"));
    assert!(codes.contains(&"LITD-CALYX-ALERT-ERROR-RATE"));
    assert!(codes.contains(&"LITD-CALYX-ALERT-CHAIN-VERIFY"));
    assert!(codes.contains(&"LITD-CALYX-ALERT-CRASH-PATTERN"));
    assert!(codes.contains(&"LITD-CALYX-ALERT-AGENT-OOD"));
    assert!(codes.contains(&"LITD-CALYX-ALERT-PERF"));
    assert!(codes.contains(&"LITD-CALYX-ALERT-METRICS-DOWN"));
    let agent_ood = stored
        .observability
        .alerts
        .iter()
        .find(|alert| alert.code == "LITD-CALYX-ALERT-AGENT-OOD")
        .unwrap();
    assert_eq!(
        agent_ood.quarantine_refs,
        vec!["calyx://metrics/issue1124#agent-ood"]
    );
    assert_eq!(stored.observability.metrics.error_rate_milli, 500);
    assert_eq!(stored.observability.metrics.metrics_endpoint_failures, 1);

    println!(
        "issue1124_observability alerts={} error_rate_milli={} max_latency_ms={} max_frame_time_ns={} vault={}",
        stored.observability.alert_count,
        stored.observability.metrics.error_rate_milli,
        stored.observability.metrics.max_latency_ms,
        stored.observability.metrics.max_frame_time_ns,
        vault_dir.display()
    );
}

#[test]
fn calyx_observability_keeps_normal_traffic_quiet() {
    let (database, _vault_dir) = database("normal");
    let stored =
        evaluate_calyx_observability(&database, "issue1124-normal", policy(), &normal_events())
            .unwrap();

    assert_eq!(stored.observability.event_count, 5);
    assert_eq!(stored.observability.alert_count, 0);
    assert!(stored.observability.alerts.is_empty());
    assert_eq!(stored.observability.metrics.error_rate_milli, 0);
}

#[test]
fn calyx_observability_invalid_inputs_fail_loud() {
    let (database, _vault_dir) = database("invalid");
    match evaluate_calyx_observability(&database, "empty", policy(), &[]) {
        Err(EngineCalyxObservabilityError::InvalidInput { field, reason }) => {
            assert_eq!(field, "events");
            assert!(reason.contains("at least one"));
        }
        other => panic!("expected empty event rejection, got {other:?}"),
    }

    let mut malformed = event("bad-error", EngineTelemetryEventKind::Error);
    malformed.error_code = None;
    match evaluate_calyx_observability(&database, "malformed", policy(), &[malformed]) {
        Err(EngineCalyxObservabilityError::InvalidInput { field, reason }) => {
            assert_eq!(field, "error_code");
            assert!(reason.contains("required"));
        }
        other => panic!("expected missing error code rejection, got {other:?}"),
    }

    let mut bad_policy = policy();
    bad_policy.max_error_rate_milli = 1001;
    match evaluate_calyx_observability(&database, "bad-policy", bad_policy, &normal_events()) {
        Err(EngineCalyxObservabilityError::InvalidInput { field, reason }) => {
            assert_eq!(field, "policy");
            assert!(reason.contains("milli values"));
        }
        other => panic!("expected policy rejection, got {other:?}"),
    }
}

fn alert_events() -> Vec<EngineTelemetryEvent> {
    let mut events = vec![
        request("req-ok", 40),
        request("req-slow", 250),
        error("err-a", "CALYX_REGISTRY_UNAVAILABLE"),
        error("err-b", "CALYX_ORACLE_INSUFFICIENT"),
        chain("chain-bad", false),
        crash("crash-a", "render-device-lost"),
        crash("crash-b", "render-device-lost"),
        agent("agent-ood", 950),
        perf("perf-slow", 40_000_000),
        metrics("metrics-down", false),
    ];
    for (index, event) in events.iter_mut().enumerate() {
        event.observed_at_ms = 1_786_000_000 + index as u64;
    }
    events
}

fn normal_events() -> Vec<EngineTelemetryEvent> {
    vec![
        request("req-ok-a", 30),
        request("req-ok-b", 35),
        chain("chain-ok", true),
        agent("agent-ok", 100),
        metrics("metrics-ok", true),
    ]
}

fn policy() -> EngineCalyxObservabilityPolicy {
    EngineCalyxObservabilityPolicy {
        policy_id: "issue1124-policy".to_string(),
        max_latency_ms: 100,
        max_error_rate_milli: 250,
        max_agent_ood_milli: 700,
        max_frame_time_ns: 16_666_667,
        max_crash_repeats: 2,
        require_chain_ok: true,
    }
}

fn request(id: &str, latency_ms: u64) -> EngineTelemetryEvent {
    let mut event = event(id, EngineTelemetryEventKind::Request);
    event.latency_ms = Some(latency_ms);
    event
}

fn error(id: &str, code: &str) -> EngineTelemetryEvent {
    let mut event = event(id, EngineTelemetryEventKind::Error);
    event.error_code = Some(code.to_string());
    event
}

fn chain(id: &str, ok: bool) -> EngineTelemetryEvent {
    let mut event = event(id, EngineTelemetryEventKind::ChainVerify);
    event.chain_ok = Some(ok);
    event
}

fn crash(id: &str, signature: &str) -> EngineTelemetryEvent {
    let mut event = event(id, EngineTelemetryEventKind::Crash);
    event.crash_signature = Some(signature.to_string());
    event
}

fn agent(id: &str, score_milli: u32) -> EngineTelemetryEvent {
    let mut event = event(id, EngineTelemetryEventKind::AgentOod);
    event.agent_ood_score_milli = Some(score_milli);
    event
}

fn perf(id: &str, frame_time_ns: u64) -> EngineTelemetryEvent {
    let mut event = event(id, EngineTelemetryEventKind::PerfFrame);
    event.frame_time_ns = Some(frame_time_ns);
    event
}

fn metrics(id: &str, ok: bool) -> EngineTelemetryEvent {
    let mut event = event(id, EngineTelemetryEventKind::MetricsEndpoint);
    event.endpoint_ok = Some(ok);
    event
}

fn event(id: &str, kind: EngineTelemetryEventKind) -> EngineTelemetryEvent {
    EngineTelemetryEvent {
        event_id: id.to_string(),
        source: "calyx://metrics/issue1124".to_string(),
        kind,
        observed_at_ms: 1_786_000_000,
        latency_ms: None,
        error_code: None,
        chain_ok: None,
        crash_signature: None,
        agent_ood_score_milli: None,
        frame_time_ns: None,
        endpoint_ok: None,
        provenance_refs: vec![format!("metrics://issue1124/{id}")],
    }
}

fn database(label: &str) -> (EngineCalyxDatabase, PathBuf) {
    let vault_dir = unique_vault_dir(label);
    (
        EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir)).unwrap(),
        vault_dir,
    )
}

fn unique_vault_dir(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "litd-issue1124-{label}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&root);
    root
}
