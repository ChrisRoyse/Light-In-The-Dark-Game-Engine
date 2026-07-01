#![cfg(windows)]

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use calyx_sextant::CALYX_SEXTANT_CUVS_UNAVAILABLE;
use calyx_sextant::index::{
    DiskAnnBuildBackend, DiskAnnBuildParams, build_diskann_graph_with_backend, cuvs_bruteforce_topk,
};
use serde_json::json;

#[test]
fn windows_cuda_build_keeps_cuvs_fail_loud_without_cpu_fallback() {
    let root = std::env::temp_dir().join(format!(
        "calyx-cuvs-windows-contract-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos()
    ));
    let graph = root.join("graph.cda");
    let graph_exists_before = graph.exists();
    assert!(!graph_exists_before, "unique graph path must start absent");
    let vectors = vec![
        (0, vec![1.0, 0.0]),
        (1, vec![0.0, 1.0]),
        (2, vec![0.70710677, 0.70710677]),
    ];
    let params = DiskAnnBuildParams {
        dim: 2,
        m_max: 2,
        ef_construction: 3,
        alpha: 1.2,
    };

    let graph_error =
        build_diskann_graph_with_backend(&graph, &vectors, params, DiskAnnBuildBackend::CuvsCagra)
            .expect_err("native Windows cuVS CAGRA must fail before writing graph");
    assert_eq!(graph_error.code, CALYX_SEXTANT_CUVS_UNAVAILABLE);
    assert!(graph_error.message.contains("native Windows"));
    let graph_exists_after = graph.exists();
    assert!(
        !graph_exists_after,
        "requested cuVS backend must not publish a CPU-built graph"
    );

    let mut dataset = vec![1.0, 0.0, 0.0, 1.0];
    let mut queries = vec![1.0, 0.0];
    let brute_force_error = cuvs_bruteforce_topk(&mut dataset, 2, 2, &mut queries, 1, 1)
        .expect_err("native Windows cuVS brute-force must fail before CUDA execution");
    assert_eq!(brute_force_error.code, CALYX_SEXTANT_CUVS_UNAVAILABLE);
    assert!(brute_force_error.message.contains("native Windows"));

    if let Ok(fsv_root) = std::env::var("CALYX_FSV_ROOT") {
        let fsv_root = std::path::PathBuf::from(fsv_root);
        fs::create_dir_all(&fsv_root).expect("create FSV root");
        let readback = json!({
            "platform": "windows",
            "cuda_feature_enabled": cfg!(feature = "cuda"),
            "cuvs_native_ffi_enabled": cfg!(all(feature = "cuda", target_os = "linux")),
            "graph_path": graph,
            "graph_exists_before": graph_exists_before,
            "graph_exists_after": graph_exists_after,
            "diskann_backend_requested": "cuvs-cagra",
            "diskann_error_code": graph_error.code,
            "diskann_error_message": graph_error.message,
            "bruteforce_rows": 2,
            "bruteforce_dim": 2,
            "bruteforce_queries": 1,
            "bruteforce_k": 1,
            "bruteforce_error_code": brute_force_error.code,
            "bruteforce_error_message": brute_force_error.message,
            "synthetic_vectors": vectors,
        });
        fs::write(
            fsv_root.join("cuvs-windows-platform-contract-readback.json"),
            serde_json::to_vec_pretty(&readback).expect("encode FSV readback"),
        )
        .expect("write FSV readback");
    }
}
