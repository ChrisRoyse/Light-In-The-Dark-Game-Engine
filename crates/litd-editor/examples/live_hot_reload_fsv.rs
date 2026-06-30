use std::{env, fs, path::PathBuf};

use litd_editor::{
    asset_products::assign_vault_model_to_unit,
    asset_vault::AssetVaultCatalog,
    history::{EditorDocument, EditorObject},
    live_hot_reload::{
        LiveHotReloadLedger, LiveHotReloadPatch, LiveHotReloadRequest,
        build_live_hot_reload_ledger, parse_live_hot_reload_ledger, read_live_hot_reload_ledger,
        write_live_hot_reload_ledger,
    },
    play::PlayCameraRig,
};
use litd_engine::{
    EngineError,
    math::{FixedVec3, Transform, Vec3},
};
use serde_json::json;
use sha2::{Digest, Sha256};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let root = env_path(
        "LITD_ISSUE1181_FSV_ROOT",
        "target/fsv/issue1181_live_hot_reload/manual",
    );
    fs::create_dir_all(&root)?;
    let aster_dir = root.join("aster");
    let ledger_path = root.join("live-hot-reload-ledger.json");
    let artifact_path = root.join("issue1181-live-hot-reload-readback.json");
    let document = fixture_document()?;

    let request = request("issue1181-manual-ledger", safe_patches());
    println!(
        "happy_path before patches={} ticks={} velocity={:?}",
        request.patches.len(),
        request.pre_reload_ticks,
        request.runtime_velocity
    );
    let ledger = build_live_hot_reload_ledger(&document, request)?;
    let writeback = write_live_hot_reload_ledger(&ledger_path, &aster_dir, &ledger)?;
    let aster = read_live_hot_reload_ledger(&aster_dir, &ledger.ledger_id)?
        .ok_or("missing live-hot-reload ledger in Aster")?;
    let parsed = parse_live_hot_reload_ledger(&aster.bytes)?;
    let state_bytes = fs::read(&ledger_path)?;
    if state_bytes != aster.bytes {
        return Err(format!("ledger state/Aster mismatch at {}", ledger_path.display()).into());
    }
    println!(
        "happy_path after_aster seq={} graph_rows={} ledger_sha={} state_matches_aster={} applied={} generation={} runtime_hash={} position={:?}",
        aster.seq,
        aster.graph_rows,
        aster.sha256,
        state_bytes == aster.bytes,
        parsed.readback.applied_live_count,
        parsed.readback.final_generation,
        parsed.readback.final_runtime_state_hash,
        parsed.final_runtime.player_position
    );

    let edge_structural = edge_structural(&document)?;
    let edge_rapid = edge_rapid(&document)?;
    let edge_position = edge_position_guard(&ledger_path, &aster_dir, &parsed, &state_bytes)?;
    let artifact = json!({
        "issue": 1181,
        "source_of_truth": "Aster Graph CF live-hot-reload ledger row plus JSON state-file readback",
        "artifact_path": artifact_path,
        "happy_path": {
            "ledger": {
                "path": ledger_path,
                "state_file_matches_aster": state_bytes == aster.bytes,
                "state_sha256": sha256_hex(&state_bytes),
                "aster_sha256": aster.sha256,
                "aster_seq": aster.seq,
                "aster_graph_rows": aster.graph_rows,
                "cell_key": writeback.cell_key,
                "index_key": writeback.index_key,
                "bytes": state_bytes.len()
            },
            "live_reload": {
                "initial_runtime": parsed.initial_runtime,
                "final_runtime": parsed.final_runtime,
                "steps": parsed.steps,
                "readback": parsed.readback
            }
        },
        "edge_cases": [edge_structural, edge_rapid, edge_position]
    });
    let artifact_bytes = serde_json::to_vec_pretty(&artifact)?;
    fs::write(&artifact_path, &artifact_bytes)?;
    let artifact_readback = fs::read(&artifact_path)?;
    if artifact_readback != artifact_bytes {
        return Err(format!("artifact readback mismatch at {}", artifact_path.display()).into());
    }
    println!(
        "wrote issue1181 live hot reload FSV artifact={} bytes={} artifact_sha={} ledger_sha={}",
        artifact_path.display(),
        artifact_readback.len(),
        sha256_hex(&artifact_readback),
        aster.sha256
    );
    Ok(())
}

fn edge_structural(document: &EditorDocument) -> Result<serde_json::Value, EngineError> {
    let ledger = build_live_hot_reload_ledger(
        document,
        request("issue1181-manual-structural", vec![structural_patch()]),
    )?;
    println!(
        "edge_structural before_generation=0 after_generation={} notice={}",
        ledger.readback.final_generation,
        ledger.steps[0].notice_code.as_deref().unwrap_or("")
    );
    Ok(json!({
        "name": "structural_change_deferred_with_notice",
        "before_generation": 0,
        "after_generation": ledger.readback.final_generation,
        "notice_code": ledger.steps[0].notice_code,
        "deferred_structural_count": ledger.readback.deferred_structural_count,
        "player_position_preserved_all": ledger.readback.player_position_preserved_all
    }))
}

fn edge_rapid(document: &EditorDocument) -> Result<serde_json::Value, EngineError> {
    let ledger =
        build_live_hot_reload_ledger(document, request("issue1181-manual-rapid", rapid_patches()))?;
    println!(
        "edge_rapid before_count=0 after_count={} generation={} runtime_hash={}",
        ledger.readback.rapid_reload_count,
        ledger.readback.final_generation,
        ledger.readback.final_runtime_state_hash
    );
    Ok(json!({
        "name": "rapid_repeated_reloads_stable",
        "before_count": 0,
        "after_count": ledger.readback.rapid_reload_count,
        "generation": ledger.readback.final_generation,
        "player_position_preserved_all": ledger.readback.player_position_preserved_all,
        "safe_patches_reflected_all": ledger.readback.safe_patches_reflected_all,
        "runtime_hash": ledger.readback.final_runtime_state_hash
    }))
}

fn edge_position_guard(
    ledger_path: &std::path::Path,
    aster_dir: &std::path::Path,
    baseline: &LiveHotReloadLedger,
    before_state: &[u8],
) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let mut bad = baseline.clone();
    bad.steps[0].runtime_after.player_position = FixedVec3::from_i32s(99, 0, 99);
    bad.steps[0].player_position_preserved = false;
    let error = write_live_hot_reload_ledger(ledger_path, aster_dir, &bad)
        .expect_err("position drift must fail")
        .to_string();
    let after_state = fs::read(ledger_path)?;
    let after_aster = read_live_hot_reload_ledger(aster_dir, &baseline.ledger_id)?
        .ok_or("missing baseline after position drift")?;
    println!(
        "edge_position before_preserved=true after_error={} state_unchanged={}",
        error,
        after_state == before_state && after_aster.bytes == before_state
    );
    Ok(json!({
        "name": "position_drift_rejected",
        "before_preserved": true,
        "after_error": error,
        "state_unchanged": after_state == before_state && after_aster.bytes == before_state
    }))
}

fn request(ledger_id: &str, patches: Vec<LiveHotReloadPatch>) -> LiveHotReloadRequest {
    LiveHotReloadRequest {
        ledger_id: ledger_id.to_string(),
        session_id: "issue1181-session".to_string(),
        project_id: "litd.project.issue1181.manual".to_string(),
        actor_id: "human.qa.ember".to_string(),
        player_object_id: "unit_playtest_hero".to_string(),
        camera_rig: PlayCameraRig::FirstPerson,
        pre_reload_ticks: 64,
        runtime_velocity: FixedVec3::from_i32s(64, 0, 0),
        patches,
    }
}

fn safe_patches() -> Vec<LiveHotReloadPatch> {
    vec![
        LiveHotReloadPatch::UnitStat {
            patch_id: "patch-hp".to_string(),
            object_id: "unit_playtest_hero".to_string(),
            stat_key: "hp".to_string(),
            value: "420".to_string(),
        },
        LiveHotReloadPatch::TextureMaterial {
            patch_id: "patch-material".to_string(),
            object_id: "unit_playtest_hero".to_string(),
            material_id: "Dawnward_Reloaded".to_string(),
        },
        LiveHotReloadPatch::TriggerFlag {
            patch_id: "patch-trigger".to_string(),
            object_id: "world".to_string(),
            trigger_id: "ember_gate_open".to_string(),
            enabled: true,
        },
    ]
}

fn rapid_patches() -> Vec<LiveHotReloadPatch> {
    (0..8)
        .map(|index| LiveHotReloadPatch::UnitStat {
            patch_id: format!("patch-rapid-{index}"),
            object_id: "unit_playtest_hero".to_string(),
            stat_key: format!("hp_{index}"),
            value: (400 + index).to_string(),
        })
        .collect()
}

fn structural_patch() -> LiveHotReloadPatch {
    LiveHotReloadPatch::StructuralAddUnit {
        patch_id: "patch-add-unit".to_string(),
        object_id: "unit_new_structural".to_string(),
        parent_id: Some("world".to_string()),
        position: FixedVec3::from_i32s(8, 0, -4),
    }
}

fn fixture_document() -> Result<EditorDocument, EngineError> {
    let mut document =
        EditorDocument::new("calyx://world/issue1181-live-hot-reload", "issue1181-rev-1")?;
    document.upsert_object(EditorObject::new(
        "world",
        "World",
        None,
        Transform::IDENTITY,
    ))?;
    document.upsert_object(
        EditorObject::new(
            "unit_playtest_hero",
            "Unit",
            Some("world".to_string()),
            Transform::from_translation(Vec3::new(3.0, 0.0, -6.0)),
        )
        .with_property("faction", "Dawnward"),
    )?;
    let record = AssetVaultCatalog::load_default_cached()
        .map_err(|error| EngineError::UiRenderInvalidConfig {
            field: "editor.live_hot_reload.fixture.asset_vault".to_string(),
            reason: error.to_string(),
        })?
        .records()
        .iter()
        .find(|record| {
            record.relative_path == "sources/quaternius/game-kit/medievaldungeon/FBX/Rock1.fbx"
        })
        .cloned()
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.live_hot_reload.fixture.asset".to_string(),
            reason: "missing Rock1 asset-vault record".to_string(),
        })?;
    assign_vault_model_to_unit(&mut document, "unit_playtest_hero", &record)?;
    Ok(document)
}

fn env_path(var: &str, default: &str) -> PathBuf {
    env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_root().join(default))
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("litd-editor is under workspace crates")
        .to_path_buf()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}
