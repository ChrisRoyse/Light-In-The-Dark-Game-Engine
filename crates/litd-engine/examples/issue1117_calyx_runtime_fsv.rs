use std::{fs, io, path::PathBuf, process};

use litd_engine::{
    calyx_runtime::{
        CALYX_RUNTIME_VRAM_BUDGET_CEILING_MIB, ENGINE_CALYX_RUNTIME_READBACK_SCHEMA,
        ENGINE_CALYX_RUNTIME_SCHEMA, EngineCalyxRuntime, EngineCalyxRuntimeConfig,
        EngineCalyxRuntimeError,
    },
    fsv_artifacts::begin_issue_run,
};
use litd_hash::sha256_hex;
use serde_json::{Value, json};

const EXPECTED_CRATES: [&str; 8] = [
    "calyx-core",
    "calyx-aster",
    "calyx-ledger",
    "calyx-assay",
    "calyx-loom",
    "calyx-oracle",
    "calyx-anneal",
    "calyx-forge",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue1117_calyx_runtime")?;

    let mut in_process = EngineCalyxRuntime::configure(EngineCalyxRuntimeConfig::in_process(
        "constellation-24",
        50,
        16_384,
        13_500,
    ))?;
    let configured = in_process.readback();
    let started = in_process.start()?;
    let warm_loaded = in_process.warm_load()?;
    let stopped = in_process.stop();
    let in_process_states = [
        configured.lifecycle_state.as_str(),
        started.lifecycle_state.as_str(),
        warm_loaded.lifecycle_state.as_str(),
        stopped.lifecycle_state.as_str(),
    ];

    let loopback_ipv4 = loopback_start("http://127.0.0.1:7766")?;
    let loopback_ipv6 = loopback_start("https://[::1]:7766")?;
    let source_files = source_file_readbacks()?;

    let expected_crates_present = EXPECTED_CRATES.iter().all(|name| {
        warm_loaded
            .linked_calyx_crates
            .iter()
            .any(|item| item == name)
    });
    let all_lifecycle_states_match =
        in_process_states == ["configured", "started", "warm_loaded", "stopped"];
    let in_process_acceptance = all_lifecycle_states_match
        && warm_loaded.transport == "in_process"
        && warm_loaded.process_boundary == "rust_crate_in_process"
        && !warm_loaded.per_call_process_allowed
        && warm_loaded.warm_load_lenses == 50
        && warm_loaded.warm_load_vram_mib == 13_500
        && warm_loaded.vram_budget_mib == 16_384
        && expected_crates_present;
    let loopback_acceptance = loopback_ipv4.transport == "loopback"
        && loopback_ipv4.process_boundary == "long_lived_loopback_service"
        && !loopback_ipv4.per_call_process_allowed
        && loopback_ipv6.transport == "loopback"
        && loopback_ipv6.process_boundary == "long_lived_loopback_service"
        && !loopback_ipv6.per_call_process_allowed;

    ensure(
        in_process_acceptance,
        "in-process runtime acceptance failed",
    )?;
    ensure(loopback_acceptance, "loopback runtime acceptance failed")?;

    let report = json!({
        "schema": "litd.engine.issue1117.calyx_runtime_fsv.v1",
        "schema_version": 1,
        "issue": 1117,
        "source_of_truth": {
            "report_path": run.report_path().display().to_string(),
            "latest_manifest_path": run.latest_manifest_path().display().to_string(),
            "current_process_id": process::id(),
            "manual_gate": "supporting generated report; manual readback must inspect this persisted JSON, manifest, source-file hashes, and Synapse health"
        },
        "runtime_contract": {
            "runtime_schema": ENGINE_CALYX_RUNTIME_SCHEMA,
            "readback_schema": ENGINE_CALYX_RUNTIME_READBACK_SCHEMA,
            "vram_ceiling_mib": CALYX_RUNTIME_VRAM_BUDGET_CEILING_MIB,
            "expected_linked_calyx_crates": EXPECTED_CRATES,
            "per_call_process_policy": "forbidden",
            "loopback_policy": "literal 127.0.0.1 or [::1] only; long-lived service boundary"
        },
        "happy_path": {
            "in_process_lifecycle": [
                {"step": "configure", "readback": configured},
                {"step": "start", "readback": started},
                {"step": "warm_load", "readback": warm_loaded},
                {"step": "stop", "readback": stopped}
            ],
            "loopback_ipv4_start": loopback_ipv4,
            "loopback_ipv6_start": loopback_ipv6,
            "source_files": source_files
        },
        "acceptance": {
            "in_process_states": in_process_states,
            "all_lifecycle_states_match": all_lifecycle_states_match,
            "expected_crates_present": expected_crates_present,
            "linked_crate_count": warm_loaded.linked_calyx_crates.len(),
            "in_process_boundary": warm_loaded.process_boundary,
            "in_process_per_call_process_allowed": warm_loaded.per_call_process_allowed,
            "warm_load_lenses": warm_loaded.warm_load_lenses,
            "warm_load_vram_mib": warm_loaded.warm_load_vram_mib,
            "vram_budget_mib": warm_loaded.vram_budget_mib,
            "loopback_ipv4_boundary": loopback_ipv4.process_boundary,
            "loopback_ipv6_boundary": loopback_ipv6.process_boundary,
            "loopback_acceptance": loopback_acceptance
        }
    });
    let readback = run.write_report(&report)?;
    println!(
        "ISSUE1117_CALYX_RUNTIME_FSV report={} sha256={} manifest={} run_id={} states={}",
        readback.path.display(),
        readback.sha256,
        readback.latest_manifest_path.display(),
        run.run_id(),
        in_process_states.join(",")
    );
    Ok(())
}

fn loopback_start(
    endpoint: &str,
) -> Result<litd_engine::calyx_runtime::EngineCalyxRuntimeReadback, EngineCalyxRuntimeError> {
    let mut runtime = EngineCalyxRuntime::configure(EngineCalyxRuntimeConfig::loopback(
        endpoint,
        "constellation-24",
        50,
        8192,
        4096,
    ))?;
    runtime.start()
}

fn source_file_readbacks() -> io::Result<Vec<Value>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    [
        "crates/litd-engine/src/calyx_runtime.rs",
        "crates/litd-engine/src/calyx_runtime_tests.rs",
        "crates/litd-engine/examples/issue1117_calyx_runtime_fsv.rs",
        "crates/litd-engine/src/lib.rs",
    ]
    .iter()
    .map(|relative| {
        let path = root.join(relative);
        let bytes = fs::read(&path)?;
        Ok(json!({
            "path": relative,
            "absolute_path": path.display().to_string(),
            "bytes": bytes.len(),
            "sha256": sha256_hex(&bytes),
        }))
    })
    .collect()
}

fn ensure(condition: bool, message: &str) -> io::Result<()> {
    if condition {
        Ok(())
    } else {
        Err(io::Error::other(message))
    }
}
