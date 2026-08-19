use std::{fs, path::Path};

use litd_editor::trigger_editor::{
    fire_unit_dies, issue733_sample_project, read_trigger_editor_project,
    save_trigger_editor_project, trigger_graph_stable_ron, trigger_graph_summary,
};
use serde_json::{Value, json};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let (fsv_run, root) = litd_editor::fsv_support::artifact_dir_from_env(
        "LITD_TRIGGER_EDITOR_ISSUE733_FSV_ROOT",
        "issue733_trigger_editor",
        "manual",
    )?;
    reset_root(&root)?;

    let project_path = root.join("trigger-editor-project.json");
    let graph_path = root.join("unit-dies-create-unit.ron");
    let report_path = root.join("issue733-trigger-editor-fsv-readback.json");
    let before = file_state(&project_path)?;
    let project = issue733_sample_project()?;
    let save = save_trigger_editor_project(&project_path, &project)?;
    let readback = read_trigger_editor_project(&project_path)?;
    let graph = project
        .graphs
        .first()
        .ok_or("sample project did not build a graph")?;
    let graph_ron = trigger_graph_stable_ron(graph)?;
    fs::write(&graph_path, graph_ron.as_bytes())?;
    let fire = fire_unit_dies(&readback.project, "unit_scout")?;
    let after = file_state(&project_path)?;
    let roundtrip_same_hash = save.sha256 == readback.sha256;
    let roundtrip_same_fingerprint = save.project_fingerprint == readback.project_fingerprint;
    let happy_expected = fire.created_unit_ids == ["unit_reinforcement_guard"]
        && fire.before_unit_count == 1
        && fire.after_unit_count == 2
        && fire.sleep_actions_ms == [250]
        && readback.graph_count == 1
        && readback.event_count == 1
        && readback.condition_count == 1
        && readback.action_count == 2
        && roundtrip_same_hash
        && roundtrip_same_fingerprint;
    if !happy_expected {
        return Err("issue733 trigger editor happy path did not observe expected state".into());
    }

    let report = json!({
        "schema": "litd.editor.issue733.trigger_editor_fsv.v1",
        "issue": 733,
        "manual_gate": "supporting report; manual FSV must inspect this JSON, graph RON, source stats, and live Triggers HWND screenshot",
        "source_of_truth": {
            "trigger_editor_project": project_path,
            "graph_ron": graph_path,
            "report": report_path
        },
        "states": {
            "before": before,
            "after": after
        },
        "happy_path": {
            "summary": trigger_graph_summary(graph),
            "readback": readback,
            "fire_unit_dies": fire,
            "roundtrip_same_hash": roundtrip_same_hash,
            "roundtrip_same_fingerprint": roundtrip_same_fingerprint,
            "graph_ron_sha256": sha256_file(&graph_path)?,
            "refs_resolved": {
                "event_unit_id": "unit_scout",
                "condition_variable": "reinforcements_enabled",
                "action_unit_type": "unit_guard_type",
                "action_region": "reinforcement_point"
            }
        }
    });
    let report_readback = fsv_run.write_json_file(&report_path, &report)?;
    let disk_report: Value = serde_json::from_slice(&fs::read(&report_path)?)?;
    if disk_report != report {
        return Err(format!("report readback mismatch at {}", report_path.display()).into());
    }
    println!(
        "ISSUE733_TRIGGER_EDITOR_FSV report={} report_sha256={} project_sha256={} graph_ron_sha256={} project_fingerprint={}",
        report_readback.path.display(),
        report_readback.sha256,
        sha256_file(&project_path)?,
        sha256_file(&graph_path)?,
        save.project_fingerprint,
    );
    Ok(())
}

fn file_state(path: &Path) -> Result<Value, Box<dyn std::error::Error>> {
    Ok(json!({
        "exists": path.exists(),
        "bytes": fs::metadata(path).map(|metadata| metadata.len()).unwrap_or(0),
        "sha256": if path.exists() { sha256_file(path)? } else { String::new() }
    }))
}

fn reset_root(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    if root.exists() {
        fs::remove_dir_all(root)?;
    }
    fs::create_dir_all(root)?;
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String, Box<dyn std::error::Error>> {
    Ok(litd_hash::sha256_hex(&fs::read(path)?))
}
