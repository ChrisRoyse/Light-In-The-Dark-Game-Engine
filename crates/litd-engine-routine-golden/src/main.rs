//! Production-profile deterministic engine golden path.
//!
//! This is an executable rather than a Cargo test target so the routine gate can execute the
//! real public engine path without building a second cfg(test) artifact. Any mismatch exits
//! non-zero with the failing source-of-truth values.

use std::{error::Error, fs, path::PathBuf};

use litd_engine::game_package::{
    LITD_LOCK_IN_POLICY, LITD_QUICK_SHARE_SCHEMA, LITD_RUNTIME_ID, RuntimePackageAssetRef,
    RuntimePackageEndpoint, RuntimePackageHostMode, compute_runtime_manifest_fingerprint,
    verify_runtime_package_admission,
};
use litd_engine::{
    editor_min_spec::{AdapterClass, EditorDegradeSettings},
    game_runtime::{CampaignKvStore, GameRuntime, TimeOfDayConfig, TimeOfDayState},
    game_runtime::{
        LITD_TRIGGER_GRAPH_SCHEMA, LoweredTrigger, LoweredTriggerGraph, TriggerAction,
        TriggerEvent, TriggerValue, TriggerVarInit,
    },
    sim::SimConfig,
};
use serde_json::json;

fn run_issue805_golden() -> Result<String, Box<dyn Error>> {
    let share_id = "issue805-golden";
    let endpoint = RuntimePackageEndpoint {
        mode: RuntimePackageHostMode::Loopback,
        host: "127.0.0.1".to_string(),
        port: 11650,
        path: format!("/share/{share_id}"),
    };
    let document_fingerprint = "issue805-document";
    let play_build_fingerprint = "issue805-play-build";
    let assets = vec![RuntimePackageAssetRef {
        product_id: "litd.asset.issue805.golden".to_string(),
        source_relative_path: "assets/issue805/golden.bin".to_string(),
        source_sha256: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
            .to_string(),
        source_bytes: 1,
    }];
    let manifest_fingerprint = compute_runtime_manifest_fingerprint(
        share_id,
        "litd-engine-routine-golden",
        LITD_RUNTIME_ID,
        &endpoint,
        document_fingerprint,
        play_build_fingerprint,
        &assets,
    )?;
    let package = json!({
        "schema": LITD_QUICK_SHARE_SCHEMA,
        "share_id": share_id,
        "package_id": "litd.quick_share.issue805_golden",
        "created_by": "litd-engine-routine-golden",
        "runtime_id": LITD_RUNTIME_ID,
        "lock_in_policy": LITD_LOCK_IN_POLICY,
        "endpoint": endpoint,
        "host_uri": "litd-share://127.0.0.1:11650/share/issue805-golden",
        "document": {"schema": "litd.lowered_document.v1", "document_id": "issue805"},
        "document_fingerprint": document_fingerprint,
        "play_build_fingerprint": play_build_fingerprint,
        "asset_count": 1,
        "assets": assets,
        "manifest_fingerprint": manifest_fingerprint,
    });
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("fsv")
        .join("issue805-package-proof");
    fs::create_dir_all(&root)?;
    let path = root.join("guest-package.litdgame.json");
    let bytes = serde_json::to_vec_pretty(&package)?;
    fs::write(&path, &bytes)?;
    let expected_sha256 = litd_hash::sha256_hex(&bytes);
    let report = verify_runtime_package_admission(
        &path,
        "litd.quick_share.issue805_golden",
        &expected_sha256,
        bytes.len(),
        "litd-engine-routine-golden",
    )?;
    if report.package_id != "litd.quick_share.issue805_golden"
        || !report.runtime_lock_verified
        || !report.playable_on_litd_runtime
    {
        return Err(format!("issue805 package proof readback mismatch: {report:?}").into());
    }
    if fs::read(&path)? != bytes {
        return Err("issue805 package source-of-truth bytes changed during admission".into());
    }
    fs::remove_file(&path)?;
    Ok(expected_sha256)
}

fn run_trigger_graph_golden() -> Result<String, Box<dyn Error>> {
    let mut graph = LoweredTriggerGraph {
        schema: LITD_TRIGGER_GRAPH_SCHEMA.to_string(),
        variables: vec![TriggerVarInit {
            name: "campaign_started".to_string(),
            value: TriggerValue::Flag(false),
        }],
        triggers: vec![LoweredTrigger {
            trigger_id: "routine_golden_campaign_start".to_string(),
            enabled: true,
            initially_on: true,
            events: vec![TriggerEvent::MapInitialization],
            conditions: Vec::new(),
            actions: vec![TriggerAction::SetVariable {
                name: "campaign_started".to_string(),
                value: TriggerValue::Flag(true),
            }],
        }],
        graph_fingerprint: String::new(),
    };
    graph.graph_fingerprint = graph.compute_fingerprint()?;
    graph.validate()?;
    if graph.variable("campaign_started").map(|entry| &entry.value)
        != Some(&TriggerValue::Flag(false))
    {
        return Err("trigger graph golden variable readback mismatch".into());
    }
    Ok(graph.graph_fingerprint)
}

fn main() -> Result<(), Box<dyn Error>> {
    let config = SimConfig::new(20)?;
    let time = TimeOfDayState::new(
        TimeOfDayConfig {
            day_length_ticks: 100,
            base_sight_radius_mm: 10_000,
            night_sight_penalty_permille: 250,
        },
        0,
        0,
    )?;
    let store = CampaignKvStore::new("routine-golden", 0)?;
    let mut first = GameRuntime::<8, 16>::new(config, 42, time.clone(), store.clone())?;
    let mut second = GameRuntime::<8, 16>::new(config, 42, time, store)?;
    let first_result = first.run_ticks(3)?;
    let second_result = second.run_ticks(3)?;
    if first_result != second_result {
        return Err(format!(
            "deterministic replay mismatch: first={first_result:?} second={second_result:?}"
        )
        .into());
    }
    let first_hash = first.combined_state_hash();
    let second_hash = second.combined_state_hash();
    if first_hash != second_hash {
        return Err(format!(
            "deterministic state hash mismatch: first={first_hash:#x} second={second_hash:#x}"
        )
        .into());
    }

    let settings = EditorDegradeSettings::defaults_for(AdapterClass::Unknown);
    settings.validate()?;
    if settings.shadow_atlas_size != 1024 || settings.viewport_resolution_scale_percent != 75 {
        return Err(format!(
            "min-spec defaults changed: shadow_atlas_size={} viewport_scale={}",
            settings.shadow_atlas_size, settings.viewport_resolution_scale_percent
        )
        .into());
    }

    let issue805_sha256 = run_issue805_golden()?;
    let trigger_graph_fingerprint = run_trigger_graph_golden()?;

    println!(
        "ENGINE_GOLDEN_PASS replay_ticks=3 state_hash={first_hash:#x} issue805_package_sha256={issue805_sha256} trigger_graph_fingerprint={trigger_graph_fingerprint} shadow_atlas_size={} viewport_scale={} ",
        settings.shadow_atlas_size, settings.viewport_resolution_scale_percent
    );
    Ok(())
}
