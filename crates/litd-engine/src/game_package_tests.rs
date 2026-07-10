use std::{fs, path::PathBuf};

use serde_json::json;

use crate::{
    fsv_artifacts::begin_issue_run,
    game_package::{
        LITD_LOCK_IN_POLICY, LITD_QUICK_SHARE_SCHEMA, LITD_RUNTIME_ID, RuntimePackageAssetRef,
        RuntimePackageEndpoint, RuntimePackageHostMode, compute_runtime_manifest_fingerprint,
        load_runtime_locked_package,
    },
};

#[test]
fn issue1165_runtime_locked_package_source_of_truth_fsv() {
    let root = test_root("source-of-truth");
    fs::create_dir_all(&root).unwrap();
    let path = root.join("ashen-reach.litdgame.json");
    let package = package_value("issue1165runtimelock", LITD_RUNTIME_ID).unwrap();
    fs::write(&path, serde_json::to_vec_pretty(&package).unwrap()).unwrap();

    println!(
        "issue1165 happy before_load path={} bytes={}",
        path.display(),
        fs::metadata(&path).unwrap().len()
    );
    let readback = load_runtime_locked_package(&path, "litd-game-cli").unwrap();
    let disk_bytes = fs::read(&path).unwrap();

    assert_eq!(readback.runtime_id, LITD_RUNTIME_ID);
    assert_eq!(readback.lock_in_policy, LITD_LOCK_IN_POLICY);
    assert!(readback.runtime_lock_verified);
    assert!(readback.manifest_integrity_verified);
    assert!(readback.playable_on_litd_runtime);
    assert_eq!(readback.assets.len(), 1);
    assert_eq!(
        readback.document["document_id"],
        "calyx://world/issue1165-runtime-lock"
    );
    assert_eq!(readback.package_bytes, disk_bytes.len());
    println!(
        "issue1165 happy after_load package={} runtime={} lock={} manifest_ok={} playable={} sha={} bytes={}",
        readback.package_id,
        readback.runtime_id,
        readback.runtime_lock_verified,
        readback.manifest_integrity_verified,
        readback.playable_on_litd_runtime,
        readback.package_sha256,
        readback.package_bytes
    );
}

#[test]
fn issue1165_runtime_package_edges_fail_closed() {
    let root = test_root("edges");
    fs::create_dir_all(&root).unwrap();

    let foreign_path = root.join("foreign-runtime.litdgame.json");
    let foreign = package_value("issue1165foreignruntime", "foreign.runtime.v1").unwrap();
    fs::write(&foreign_path, serde_json::to_vec_pretty(&foreign).unwrap()).unwrap();
    let before_bytes = fs::read(&foreign_path).unwrap();
    let foreign_error = load_runtime_locked_package(&foreign_path, "litd-game-cli")
        .unwrap_err()
        .to_string();
    let after_bytes = fs::read(&foreign_path).unwrap();
    assert_eq!(before_bytes, after_bytes);
    assert!(foreign_error.contains("runtime_lock"));
    println!(
        "issue1165 edge_foreign before_bytes={} after_bytes={} state_unchanged={} error={}",
        before_bytes.len(),
        after_bytes.len(),
        before_bytes == after_bytes,
        foreign_error
    );

    let tampered_path = root.join("tampered-manifest.litdgame.json");
    let mut tampered = package_value("issue1165tampered", LITD_RUNTIME_ID).unwrap();
    tampered["manifest_fingerprint"] = json!("0000000000000000");
    fs::write(
        &tampered_path,
        serde_json::to_vec_pretty(&tampered).unwrap(),
    )
    .unwrap();
    let before_bytes = fs::read(&tampered_path).unwrap();
    let tampered_error = load_runtime_locked_package(&tampered_path, "litd-game-cli")
        .unwrap_err()
        .to_string();
    let after_bytes = fs::read(&tampered_path).unwrap();
    assert_eq!(before_bytes, after_bytes);
    assert!(tampered_error.contains("manifest_fingerprint"));
    println!(
        "issue1165 edge_tampered before_bytes={} after_bytes={} state_unchanged={} error={}",
        before_bytes.len(),
        after_bytes.len(),
        before_bytes == after_bytes,
        tampered_error
    );

    let wrong_extension_path = root.join("portable-export.json");
    fs::write(
        &wrong_extension_path,
        serde_json::to_vec_pretty(&package_value("issue1165extension", LITD_RUNTIME_ID).unwrap())
            .unwrap(),
    )
    .unwrap();
    let before_exists = wrong_extension_path.exists();
    let extension_error = load_runtime_locked_package(&wrong_extension_path, "litd-game-cli")
        .unwrap_err()
        .to_string();
    assert!(wrong_extension_path.exists());
    assert!(extension_error.contains("package_path.extension"));
    println!(
        "issue1165 edge_extension before_exists={} after_exists={} error={}",
        before_exists,
        wrong_extension_path.exists(),
        extension_error
    );
}

fn package_value(
    share_id: &str,
    runtime_id: &str,
) -> Result<serde_json::Value, crate::EngineError> {
    let endpoint = RuntimePackageEndpoint {
        mode: RuntimePackageHostMode::Loopback,
        host: "127.0.0.1".to_string(),
        port: 11650,
        path: format!("/share/{share_id}"),
    };
    let assets = vec![RuntimePackageAssetRef {
        product_id: "litd.asset.issue1165.locked.mesh".to_string(),
        source_relative_path: "assets/issue1165/locked.mesh".to_string(),
        source_sha256: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
            .to_string(),
        source_bytes: 2048,
    }];
    let document_fingerprint = "1165ad0c1165ad0c";
    let play_build_fingerprint = "1165beef1165beef";
    let manifest_fingerprint = compute_runtime_manifest_fingerprint(
        share_id,
        "agent.issue1165",
        runtime_id,
        &endpoint,
        document_fingerprint,
        play_build_fingerprint,
        &assets,
    )?;
    let host_uri = endpoint.uri();
    let asset_count = assets.len();
    Ok(json!({
        "schema": LITD_QUICK_SHARE_SCHEMA,
        "share_id": share_id,
        "package_id": format!("litd.quick_share.{share_id}"),
        "created_by": "agent.issue1165",
        "runtime_id": runtime_id,
        "lock_in_policy": LITD_LOCK_IN_POLICY,
        "endpoint": endpoint,
        "host_uri": host_uri,
        "document": {
            "schema": "litd.lowered_document.v1",
            "document_id": "calyx://world/issue1165-runtime-lock"
        },
        "document_fingerprint": document_fingerprint,
        "play_build_fingerprint": play_build_fingerprint,
        "asset_count": asset_count,
        "assets": assets,
        "manifest_fingerprint": manifest_fingerprint
    }))
}

fn test_root(label: &str) -> PathBuf {
    begin_issue_run("issue1165_game_package")
        .unwrap()
        .artifact_dir(label)
        .unwrap()
}
