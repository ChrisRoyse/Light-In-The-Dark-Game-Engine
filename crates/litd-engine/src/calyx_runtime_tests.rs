use crate::calyx_runtime::{EngineCalyxRuntime, EngineCalyxRuntimeConfig, EngineCalyxRuntimeError};

#[test]
fn in_process_calyx_runtime_lifecycle_warm_loads_panel() {
    let config = EngineCalyxRuntimeConfig::in_process("constellation-24", 50, 16_384, 13_500);
    let mut runtime = EngineCalyxRuntime::configure(config).unwrap();

    let started = runtime.start().unwrap();
    assert_eq!(started.transport, "in_process");
    assert_eq!(started.lifecycle_state, "started");
    assert_eq!(started.process_boundary, "rust_crate_in_process");
    assert!(!started.per_call_process_allowed);
    assert!(
        started
            .linked_calyx_crates
            .contains(&"calyx-core".to_string())
    );
    assert!(
        started
            .linked_calyx_crates
            .contains(&"calyx-aster".to_string())
    );

    let warm = runtime.warm_load().unwrap();
    assert_eq!(warm.lifecycle_state, "warm_loaded");
    assert_eq!(warm.warm_load_lenses, 50);
    assert_eq!(warm.warm_load_vram_mib, 13_500);
    assert_eq!(warm.vram_budget_mib, 16_384);
    println!(
        "issue1117_runtime transport={} state={} lenses={} vram={}/{} boundary={}",
        warm.transport,
        warm.lifecycle_state,
        warm.warm_load_lenses,
        warm.warm_load_vram_mib,
        warm.vram_budget_mib,
        warm.process_boundary
    );
}

#[test]
fn loopback_runtime_requires_long_lived_loopback_endpoint() {
    let config = EngineCalyxRuntimeConfig::loopback(
        "http://127.0.0.1:7766",
        "constellation-24",
        50,
        8192,
        4096,
    );
    let mut runtime = EngineCalyxRuntime::configure(config).unwrap();
    let readback = runtime.start().unwrap();

    assert_eq!(readback.transport, "loopback");
    assert_eq!(readback.process_boundary, "long_lived_loopback_service");
    assert!(!readback.per_call_process_allowed);
}

#[test]
fn calyx_runtime_invalid_configs_fail_loud() {
    let mut per_call = EngineCalyxRuntimeConfig::in_process("constellation-24", 50, 8192, 4096);
    per_call.per_call_process_allowed = true;
    match EngineCalyxRuntime::configure(per_call) {
        Err(EngineCalyxRuntimeError::InvalidConfig { field, reason }) => {
            assert_eq!(field, "per_call_process_allowed");
            assert!(reason.contains("forbidden"));
        }
        other => panic!("expected per-call process rejection, got {other:?}"),
    }

    let bad_endpoint = EngineCalyxRuntimeConfig::loopback(
        "http://192.168.1.5:7766",
        "constellation-24",
        50,
        8192,
        4096,
    );
    match EngineCalyxRuntime::configure(bad_endpoint) {
        Err(EngineCalyxRuntimeError::InvalidConfig { field, reason }) => {
            assert_eq!(field, "transport.endpoint");
            assert!(reason.contains("127.0.0.1"));
        }
        other => panic!("expected non-loopback rejection, got {other:?}"),
    }

    let over_budget = EngineCalyxRuntimeConfig::in_process("constellation-24", 50, 8192, 9000);
    match EngineCalyxRuntime::configure(over_budget) {
        Err(EngineCalyxRuntimeError::InvalidConfig { field, reason }) => {
            assert_eq!(field, "warm_load_vram_mib");
            assert!(reason.contains("must not exceed"));
        }
        other => panic!("expected over-budget rejection, got {other:?}"),
    }

    let mut runtime = EngineCalyxRuntime::configure(EngineCalyxRuntimeConfig::in_process(
        "constellation-24",
        50,
        8192,
        4096,
    ))
    .unwrap();
    match runtime.warm_load() {
        Err(EngineCalyxRuntimeError::InvalidState {
            operation,
            actual,
            expected,
        }) => {
            assert_eq!(operation, "warm_load");
            assert_eq!(actual, "configured");
            assert_eq!(expected, "started");
        }
        other => panic!("expected warm-load state rejection, got {other:?}"),
    }
}
