#![cfg(windows)]

use std::fs;
use std::sync::Arc;

use calyxd::metrics::{
    CALYX_ZFS_INTEGRITY_UNSUPPORTED, CalyxMetrics, ChainVerifyMetrics, ZFS_INTEGRITY_SOURCE,
    ZfsDatasetChecksum, ZfsIntegritySnapshot, ZfsPoolIntegrity, collect_default_zfs_integrity,
    collect_zfs_integrity,
};
use serde_json::json;

const VAULT: &str = "C:/calyx/fsv-zfs-windows-contract";

#[test]
fn windows_zfs_metrics_contract_is_explicit_and_does_not_spawn_zfs() {
    let chain = Arc::new(ChainVerifyMetrics::new(&[VAULT.to_string()]));
    let metrics = CalyxMetrics::new(Arc::clone(&chain), &[VAULT.to_string()]);
    let before_text = metrics.encode_text().expect("encode before metrics");
    assert_line(
        &before_text,
        "calyx_zfs_integrity_source_supported{source=\"zfs-cli\"} 0",
    );
    assert_line(
        &before_text,
        "calyx_zfs_integrity_unsupported{code=\"CALYX_ZFS_INTEGRITY_UNSUPPORTED\",source=\"zfs-cli\"} 0",
    );

    let default_snapshot = collect_default_zfs_integrity().expect("default Windows contract");
    assert_unsupported_snapshot(&default_snapshot);
    let custom_snapshot =
        collect_zfs_integrity(&["hotpool/calyx"], 1_770_000_000).expect("custom Windows contract");
    assert_unsupported_snapshot(&custom_snapshot);

    metrics.record_zfs_integrity(&default_snapshot);
    let unsupported_text = metrics.encode_text().expect("encode unsupported metrics");
    assert_line(
        &unsupported_text,
        "calyx_zfs_integrity_source_supported{source=\"zfs-cli\"} 0",
    );
    assert_line(
        &unsupported_text,
        "calyx_zfs_integrity_unsupported{code=\"CALYX_ZFS_INTEGRITY_UNSUPPORTED\",source=\"zfs-cli\"} 1",
    );

    let supported_snapshot = ZfsIntegritySnapshot {
        source_supported: true,
        unsupported_code: None,
        datasets: vec![ZfsDatasetChecksum {
            dataset: "hotpool/calyx".to_string(),
            enabled: true,
        }],
        pools: vec![ZfsPoolIntegrity {
            pool: "hotpool".to_string(),
            healthy: true,
            cksum_errors: 0,
            scrub_age_seconds: Some(86_400),
        }],
    };
    metrics.record_zfs_integrity(&supported_snapshot);
    let supported_text = metrics.encode_text().expect("encode supported metrics");
    assert_line(
        &supported_text,
        "calyx_zfs_integrity_source_supported{source=\"zfs-cli\"} 1",
    );
    assert_line(
        &supported_text,
        "calyx_zfs_integrity_unsupported{code=\"CALYX_ZFS_INTEGRITY_UNSUPPORTED\",source=\"zfs-cli\"} 0",
    );
    assert_line(
        &supported_text,
        "calyx_zfs_dataset_checksum_enabled{dataset=\"hotpool/calyx\"} 1",
    );

    if let Ok(root) = std::env::var("CALYX_FSV_ROOT") {
        let root = std::path::PathBuf::from(root);
        fs::create_dir_all(&root).expect("create FSV root");
        let readback = json!({
            "platform": "windows",
            "source": ZFS_INTEGRITY_SOURCE,
            "unsupported_code": CALYX_ZFS_INTEGRITY_UNSUPPORTED,
            "before": {
                "source_supported": line_value(&before_text, "calyx_zfs_integrity_source_supported"),
                "unsupported": line_value(&before_text, "calyx_zfs_integrity_unsupported"),
            },
            "after_default_collect": {
                "source_supported": default_snapshot.source_supported,
                "unsupported_code": default_snapshot.unsupported_code,
                "dataset_count": default_snapshot.datasets.len(),
                "pool_count": default_snapshot.pools.len(),
                "metric_source_supported": line_value(&unsupported_text, "calyx_zfs_integrity_source_supported"),
                "metric_unsupported": line_value(&unsupported_text, "calyx_zfs_integrity_unsupported"),
            },
            "after_custom_collect": {
                "source_supported": custom_snapshot.source_supported,
                "unsupported_code": custom_snapshot.unsupported_code,
                "dataset_count": custom_snapshot.datasets.len(),
                "pool_count": custom_snapshot.pools.len(),
            },
            "after_supported_record": {
                "source_supported": supported_snapshot.source_supported,
                "metric_source_supported": line_value(&supported_text, "calyx_zfs_integrity_source_supported"),
                "metric_unsupported": line_value(&supported_text, "calyx_zfs_integrity_unsupported"),
                "dataset_checksum_enabled": line_value(&supported_text, "calyx_zfs_dataset_checksum_enabled{dataset=\"hotpool/calyx\"}"),
            }
        });
        fs::write(
            root.join("zfs-windows-contract-readback.json"),
            serde_json::to_vec_pretty(&readback).expect("encode FSV readback"),
        )
        .expect("write FSV readback");
    }
}

fn assert_unsupported_snapshot(snapshot: &ZfsIntegritySnapshot) {
    assert!(!snapshot.source_supported);
    assert_eq!(
        snapshot.unsupported_code.as_deref(),
        Some(CALYX_ZFS_INTEGRITY_UNSUPPORTED)
    );
    assert!(snapshot.datasets.is_empty());
    assert!(snapshot.pools.is_empty());
}

fn assert_line(text: &str, expected: &str) {
    assert!(
        text.lines().any(|line| line == expected),
        "expected {expected:?} in:\n{text}"
    );
}

fn line_value(text: &str, prefix: &str) -> Option<i64> {
    text.lines()
        .find(|line| line.starts_with(prefix))
        .and_then(|line| line.split_whitespace().last())
        .and_then(|value| value.parse::<i64>().ok())
}
