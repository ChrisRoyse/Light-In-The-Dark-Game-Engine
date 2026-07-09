use std::{
    fs,
    path::{Path, PathBuf},
};

use calyx_assay::{A37_DIVERSITY_GATE_PASSED, MIN_ASSAY_SAMPLES};
use calyx_core::{Anchor, AnchorKind, AnchorValue, SlotId, SlotVector};
use calyx_registry::{
    CapabilitySignalKind, LensRuntime, audit_vault_registry_contracts, load_vault_panel_state,
    signal_kind_from_spec,
};
use litd_engine::{
    calyx_content::{
        EngineCalyxContentError, EngineCalyxContentStore, EngineContentKind,
        EngineContentMeasurementConfig, EngineContentRecord, EngineContentSource,
        read_engine_content_assay, store_engine_content_assay,
    },
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
    fsv_artifacts::begin_issue_run,
};
use serde_json::{Value, json};

#[path = "issue1456_engine_content_measurement_fsv/fixture.rs"]
mod fixture;

const REAL_PANEL_VAULT: &str = r"C:\calyx\vaults\01KW55180E4DJ22F61AYQRNZS3";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    match std::env::args().nth(1).as_deref() {
        Some("--unavailable-edge") => run_unavailable_edge(),
        Some("--happy") | None => run_happy(),
        Some(other) => {
            Err(format!("unknown mode {other}; use --happy or --unavailable-edge").into())
        }
    }
}

fn run_happy() -> Result<(), Box<dyn std::error::Error>> {
    let run = begin_issue_run("issue1456_engine_content_measurement")?;
    let vault_dir = run.run_dir().join("engine-aster-vault");
    let real_panel_vault = PathBuf::from(REAL_PANEL_VAULT);
    let registry_audit = audit_vault_registry_contracts(&real_panel_vault)?;
    if !registry_audit.valid {
        return Err("real panel registry contract audit failed".into());
    }
    let measurement =
        EngineContentMeasurementConfig::from_loaded_cpu_explicit_panel_vault(&real_panel_vault)?;
    let database = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir))?;
    let store = EngineCalyxContentStore::with_measurement_config(database.clone(), measurement);
    let mut readbacks = Vec::new();
    let mut labels = Vec::new();
    for idx in 0..MIN_ASSAY_SAMPLES {
        let positive = idx % 2 == 0;
        labels.push(positive);
        let record = content_record(idx, positive);
        readbacks.push(store.put_content(&record)?);
    }
    let first = store.get_content_for_editor(EngineContentKind::Story, "story-issue1456-00")?;
    let assay_gate = content_assay_gate_summary(&database, &readbacks, &labels)?;
    let assay_gate_satisfied = assay_gate["passed"].as_bool().unwrap_or(false);
    let roster = measured_real_roster(&real_panel_vault, &first)?;
    let sub_ten = sub_ten_edge(&database)?;
    let sub_ten_fails_closed = sub_ten_edge_passed(&sub_ten);
    let report = json!({
        "schema": "litd.engine.issue1456.measurement_fsv.v1",
        "issue": 1456,
        "mode": "happy",
        "source_of_truth": {
            "report_path": run.report_path().display().to_string(),
            "latest_manifest_path": run.latest_manifest_path().display().to_string(),
            "engine_vault_dir": vault_dir.display().to_string(),
            "real_panel_vault": real_panel_vault.display().to_string(),
            "measurement_policy": "vault_cpu_explicit_dense_onnx",
            "manual_gate": "Manual Synapse FSV must read this report, the latest manifest, and the persisted Aster rows under engine_vault_dir; command success alone is not proof."
        },
        "sufficiency_argument": "The minimal sufficient labeled corpus is MIN_ASSAY_SAMPLES=50 because Calyx ensemble_card fails closed below that count. The run uses 25 positive and 25 negative known-I/O records plus a real loaded constellation-24 panel derived from frozen vault artifacts. A37 phase-exit is satisfied only when the assay row persists with gate_passed or when diagnostic_only is refused before persistence.",
        "registry_contract_audit": {
            "checked_count": registry_audit.checked_count,
            "valid": registry_audit.valid,
            "diff_count": registry_audit.diffs.len()
        },
        "content_readback": content_readback_summary(&first, &roster),
        "assay_gate": assay_gate,
        "edges": {
            "sub_ten_panel": sub_ten,
            "single_class_assay_labels": single_class_assay_edge(&database, &readbacks)?
        },
        "vault_readback": vault_readback(&vault_dir)?,
        "acceptance": {
            "real_panel_registry_contracts_valid": registry_audit.valid,
            "measured_learned_lenses_at_least_10": first.measurement.measured_learned_lenses >= 10,
            "association_families_at_least_2": first.measurement.association_family_count >= 2,
            "all_measured_slots_non_absent": roster.iter().all(|row| row["vector"]["kind"] != "absent"),
            "synthetic_testpass_anchor_dropped": first.measurement.dropped_synthetic_anchor_count >= 1 && first.constellation.anchors.is_empty(),
            "a37_gate_satisfied": assay_gate_satisfied,
            "sub_ten_fails_closed": sub_ten_fails_closed,
        }
    });
    let readback = run.write_report(&report)?;
    if !assay_gate_satisfied {
        return Err("A37 gate was neither persisted gate_passed nor refused fail-closed".into());
    }
    println!(
        "ISSUE1456_CONTENT_MEASUREMENT_FSV report={} sha256={} samples={} measured_lenses={} a37_gate_satisfied={} vault={}",
        readback.path.display(),
        readback.sha256,
        readbacks.len(),
        first.measurement.measured_learned_lenses,
        assay_gate_satisfied,
        vault_dir.display()
    );
    Ok(())
}

fn run_unavailable_edge() -> Result<(), Box<dyn std::error::Error>> {
    let run = begin_issue_run("issue1456_engine_content_measurement_unavailable")?;
    let vault_dir = run.run_dir().join("engine-aster-vault");
    let database = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir))?;
    let store = EngineCalyxContentStore::new(database);
    let result = store.put_content(&content_record(0, true));
    let edge = measurement_error_edge(result);
    if edge["passed"] != true {
        return Err(format!("expected unavailable embedder failure, got {edge}").into());
    }
    let report = json!({
        "schema": "litd.engine.issue1456.measurement_fsv.v1",
        "issue": 1456,
        "mode": "unavailable-edge",
        "source_of_truth": {
            "report_path": run.report_path().display().to_string(),
            "latest_manifest_path": run.latest_manifest_path().display().to_string(),
            "engine_vault_dir": vault_dir.display().to_string(),
            "manual_gate": "Run this mode from a shell with ORT_DYLIB_PATH and CALYX_ORT_CAPI removed; manually inspect the report and environment readback."
        },
        "environment_readback": {
            "ORT_DYLIB_PATH_present": std::env::var_os("ORT_DYLIB_PATH").is_some(),
            "CALYX_ORT_CAPI_present": std::env::var_os("CALYX_ORT_CAPI").is_some()
        },
        "edge": edge
    });
    let readback = run.write_report(&report)?;
    println!(
        "ISSUE1456_UNAVAILABLE_EDGE_FSV report={} sha256={} passed={}",
        readback.path.display(),
        readback.sha256,
        readback.json["edge"]["passed"]
    );
    Ok(())
}

fn content_assay_gate_summary(
    database: &EngineCalyxDatabase,
    readbacks: &[litd_engine::calyx_content::EngineContentConstellationReadback],
    labels: &[bool],
) -> Result<Value, EngineCalyxContentError> {
    let assay_id = "issue1456-real-panel-content-assay";
    match store_engine_content_assay(database, assay_id, readbacks, labels) {
        Ok(stored) => {
            let assay = read_engine_content_assay(database, assay_id)?;
            let gate = &assay.report.ensemble.a37_diversity;
            let gate_passed = gate.status == A37_DIVERSITY_GATE_PASSED
                && gate.family_span_pass
                && gate.redundancy_bound_pass
                && gate.no_collapse_pass;
            Ok(json!({
                "passed": gate_passed && stored.database.sha256 == assay.database.sha256,
                "outcome": "gate_passed_persisted",
                "stored_row_sha256": stored.database.sha256,
                "read_row_sha256": assay.database.sha256,
                "row_id": assay.database.id,
                "row_key": assay.database.row_key,
                "sample_count": assay.report.sample_count,
                "positive_count": assay.report.positive_count,
                "negative_count": assay.report.negative_count,
                "measured_learned_lenses": assay.report.measured_learned_lenses,
                "assayed_dense_lenses": assay.report.assayed_dense_lenses,
                "sufficiency_state": assay.report.sufficiency_state,
                "ensemble_sufficient": assay.report.ensemble.sufficient,
                "panel_bits": assay.report.ensemble.panel_bits,
                "anchor_entropy_bits": assay.report.ensemble.anchor_entropy_bits,
                "n_eff": assay.report.ensemble.n_eff,
                "deficit_bits": assay.report.ensemble.deficit_bits,
                "a37_diversity": gate,
                "keep_count": assay.report.ensemble.keep_count,
                "park_count": assay.report.ensemble.park_count,
                "retire_count": assay.report.ensemble.retire_count
            }))
        }
        Err(EngineCalyxContentError::Measurement { phase, reason }) if phase == "a37_gate" => {
            let row_absent_after_failure = matches!(
                read_engine_content_assay(database, assay_id),
                Err(EngineCalyxContentError::Persistence(_))
            );
            Ok(json!({
                "passed": row_absent_after_failure
                    && reason.contains("status=diagnostic_only")
                    && reason.contains("no_collapse_pass=false"),
                "outcome": "diagnostic_only_failed_closed",
                "phase": phase,
                "reason": reason,
                "row_absent_after_failure": row_absent_after_failure
            }))
        }
        Err(EngineCalyxContentError::Measurement { phase, reason })
            if phase == "assay" && reason.contains("dense-only surrogate") =>
        {
            let row_absent_after_failure = matches!(
                read_engine_content_assay(database, assay_id),
                Err(EngineCalyxContentError::Persistence(_))
            );
            Ok(json!({
                "passed": row_absent_after_failure
                    && reason.contains("exact sparse/multi A37 admission is required"),
                "outcome": "dense_only_surrogate_failed_closed",
                "phase": phase,
                "reason": reason,
                "row_absent_after_failure": row_absent_after_failure
            }))
        }
        Err(error) => Ok(json!({
            "passed": false,
            "outcome": "unexpected_error",
            "message": error.to_string()
        })),
    }
}

fn content_record(index: usize, positive: bool) -> EngineContentRecord {
    let theme = if positive {
        "radiant ward healing sanctuary dawn mercy protects villagers"
    } else {
        "venom mire curse famine dusk cruelty poisons raiders"
    };
    let id = format!("story-issue1456-{index:02}");
    EngineContentRecord {
        kind: EngineContentKind::Story,
        id: id.clone(),
        display_name: format!("Issue 1456 measured story {index:02}"),
        payload: json!({
            "id": id,
            "assay_positive": positive,
            "known_label": if positive { "protective" } else { "harmful" },
            "scene_text": format!("{theme} sample {index:02}"),
            "expected_known_io": if positive { 4 } else { 2 }
        }),
        source: EngineContentSource {
            path: format!("synthetic://issue1456/{index:02}"),
            author: "issue1456-fsv".to_string(),
            source_hash: litd_hash::sha256_hex(format!("issue1456:{index}:{positive}").as_bytes()),
        },
        anchors: vec![Anchor {
            kind: AnchorKind::TestPass,
            value: AnchorValue::Bool(true),
            source: "issue1456_synthetic_self_attestation_probe".to_string(),
            observed_at: 1_786_000_000,
            confidence: 1.0,
        }],
    }
}

fn content_readback_summary(
    readback: &litd_engine::calyx_content::EngineContentConstellationReadback,
    roster: &[Value],
) -> Value {
    json!({
        "row_id": readback.database.id,
        "row_key": readback.database.row_key,
        "row_sha256": readback.database.sha256,
        "graph_rows": readback.database.graph_rows,
        "cx_id": readback.cx_id,
        "modality": format!("{:?}", readback.constellation.modality),
        "ungrounded": readback.constellation.flags.ungrounded,
        "degraded": readback.constellation.flags.degraded,
        "persisted_anchor_count": readback.constellation.anchors.len(),
        "measurement": readback.measurement,
        "measured_real_roster": roster,
    })
}

fn measured_real_roster(
    panel_vault: &Path,
    readback: &litd_engine::calyx_content::EngineContentConstellationReadback,
) -> Result<Vec<Value>, EngineCalyxContentError> {
    let state = load_vault_panel_state(panel_vault).map_err(|error| {
        EngineCalyxContentError::Measurement {
            phase: "fsv.load_panel".to_string(),
            reason: format!("{}: {}", error.code, error.message),
        }
    })?;
    let mut roster = Vec::new();
    for slot_id in &readback.measurement.measured_slot_ids {
        let slot_id = SlotId::new(*slot_id);
        let slot = state
            .panel
            .slots
            .iter()
            .find(|slot| slot.slot_id == slot_id)
            .ok_or_else(|| EngineCalyxContentError::Measurement {
                phase: "fsv.roster".to_string(),
                reason: format!("missing measured slot {}", slot_id.get()),
            })?;
        let spec = state.registry.lens_spec(slot.lens_id).ok_or_else(|| {
            EngineCalyxContentError::Measurement {
                phase: "fsv.roster".to_string(),
                reason: format!("missing LensSpec for slot {}", slot_id.get()),
            }
        })?;
        roster.push(json!({
            "slot_id": slot_id.get(),
            "slot_key": slot.slot_key.key(),
            "lens_id": slot.lens_id.to_string(),
            "lens_name": spec.name,
            "signal_kind": format!("{:?}", signal_kind_from_spec(spec)),
            "is_learned_encoder": signal_kind_from_spec(spec) == CapabilitySignalKind::LearnedEncoder,
            "runtime": runtime_label(&spec.runtime),
            "shape": format!("{:?}", slot.shape),
            "vector": readback.constellation.slots.get(&slot_id).map(slot_vector_summary).unwrap_or_else(|| json!({"kind": "missing"})),
            "non_dense_full_vector": non_dense_full_vector_metadata(&readback.constellation.metadata, slot_id)
        }));
    }
    Ok(roster)
}

fn non_dense_full_vector_metadata(
    metadata: &std::collections::BTreeMap<String, String>,
    slot_id: SlotId,
) -> Value {
    let prefix = format!("non_dense_slot_{}", slot_id.get());
    let mut out = serde_json::Map::new();
    for key in [
        "kind",
        "full_sha256",
        "full_bytes",
        "dim",
        "full_entries",
        "stored_preview_entries",
        "token_dim",
        "full_tokens",
        "full_floats",
        "stored_preview_tokens",
    ] {
        let metadata_key = format!("{prefix}_{key}");
        if let Some(value) = metadata.get(&metadata_key) {
            out.insert(key.to_string(), json!(value));
        }
    }
    Value::Object(out)
}

fn slot_vector_summary(vector: &SlotVector) -> Value {
    match vector {
        SlotVector::Dense { dim, data } => json!({
            "kind": "dense",
            "dim": dim,
            "len": data.len(),
            "finite": data.iter().all(|value| value.is_finite()),
            "l2": data.iter().map(|value| value * value).sum::<f32>().sqrt()
        }),
        SlotVector::Sparse { entries, .. } => json!({
            "kind": "sparse",
            "entries": entries.len()
        }),
        SlotVector::Multi { token_dim, tokens } => json!({
            "kind": "multi",
            "token_dim": token_dim,
            "tokens": tokens.len()
        }),
        SlotVector::Absent { reason } => json!({
            "kind": "absent",
            "reason": format!("{:?}", reason)
        }),
    }
}

fn runtime_label(runtime: &LensRuntime) -> String {
    format!("{runtime:?}")
}

fn sub_ten_edge(database: &EngineCalyxDatabase) -> Result<Value, EngineCalyxContentError> {
    let store = EngineCalyxContentStore::with_measurement_config(
        database.clone(),
        EngineContentMeasurementConfig::from_preloaded_state(
            "preloaded:fsv-sub-ten",
            fixture::fixture_panel_state(9),
        ),
    );
    Ok(measurement_error_edge(
        store.put_content(&content_record(900, true)),
    ))
}

fn sub_ten_edge_passed(edge: &Value) -> bool {
    edge["passed"] == true && edge["phase"] == "panel_gate"
}

fn single_class_assay_edge(
    database: &EngineCalyxDatabase,
    readbacks: &[litd_engine::calyx_content::EngineContentConstellationReadback],
) -> Result<Value, EngineCalyxContentError> {
    let labels = vec![true; readbacks.len()];
    match store_engine_content_assay(database, "issue1456-single-class-edge", readbacks, &labels) {
        Err(EngineCalyxContentError::InvalidContent { field, reason }) => Ok(json!({
            "passed": field == "content_assay.labels",
            "error_kind": "invalid_content",
            "field": field,
            "reason": reason
        })),
        Err(error) => Ok(json!({
            "passed": false,
            "error_kind": "unexpected_error",
            "message": error.to_string()
        })),
        Ok(_) => Ok(json!({
            "passed": false,
            "error_kind": "missing_error",
            "message": "single-class assay labels unexpectedly succeeded"
        })),
    }
}

fn measurement_error_edge(
    result: Result<
        litd_engine::calyx_content::EngineContentConstellationReadback,
        EngineCalyxContentError,
    >,
) -> Value {
    match result {
        Err(EngineCalyxContentError::Measurement { phase, reason }) => json!({
            "passed": reason.contains("at least 10")
                || reason.contains("CALYX_LENS_UNREACHABLE")
                || reason.contains("ORT_DYLIB_PATH")
                || reason.contains("CALYX_ORT_CAPI"),
            "error_kind": "measurement",
            "phase": phase,
            "reason": reason
        }),
        Err(error) => json!({
            "passed": false,
            "error_kind": "unexpected_error",
            "message": error.to_string()
        }),
        Ok(readback) => json!({
            "passed": false,
            "error_kind": "missing_error",
            "message": "measurement unexpectedly succeeded",
            "row_sha256": readback.database.sha256
        }),
    }
}

fn vault_readback(vault_dir: &Path) -> Result<Value, EngineCalyxContentError> {
    let mut files = Vec::new();
    collect_files(vault_dir, &mut files)?;
    files.sort_by(|left, right| left["path"].as_str().cmp(&right["path"].as_str()));
    Ok(json!({
        "file_count": files.len(),
        "first_files": files.into_iter().take(16).collect::<Vec<_>>()
    }))
}

fn collect_files(path: &Path, out: &mut Vec<Value>) -> Result<(), EngineCalyxContentError> {
    for entry in fs::read_dir(path).map_err(content_store_failed)? {
        let entry = entry.map_err(content_store_failed)?;
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, out)?;
        } else {
            let bytes = fs::read(&path).map_err(content_store_failed)?;
            out.push(json!({
                "path": path.display().to_string(),
                "bytes": bytes.len(),
                "sha256": litd_hash::sha256_hex(&bytes)
            }));
        }
    }
    Ok(())
}

fn content_store_failed(error: impl std::fmt::Display) -> EngineCalyxContentError {
    EngineCalyxContentError::Codec(error.to_string())
}
