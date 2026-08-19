use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use calyx_forge::QuantLevel;
use litd_engine::EngineError;
use litd_engine::forge_compute::{
    EngineForgeComputeService, ForgeComputeBackend, ForgeComputeConfig, ForgeComputeProbeReport,
    ForgeQuantizationReport,
};
use serde::{Deserialize, Serialize};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let artifact_path = artifact_path();
    let backend = requested_backend()?;
    let config = match backend {
        ForgeComputeBackend::Cpu => ForgeComputeConfig::cpu_reference(),
        ForgeComputeBackend::Cuda => ForgeComputeConfig::cuda_required(0),
    };
    let service = EngineForgeComputeService::new(config)?;

    let probe = service.run_known_probe()?;
    let quant_bits8 = service.quantize_known_vector(QuantLevel::Bits8, 0.001)?;
    let quant_mxfp8 = service.quantize_known_vector(QuantLevel::Bits8Fp, 0.001)?;
    let quant_mxfp4 = service.quantize_known_vector(QuantLevel::Bits4Fp, 0.05)?;
    let mut artifact = ManualFsvArtifact {
        issue: 1200,
        source_of_truth: artifact_path.display().to_string(),
        backend_requested: backend,
        happy_path: HappyPath {
            probe,
            quant_bits8,
            quant_mxfp8,
            quant_mxfp4,
        },
        source_truth_readback: None,
    };
    write_artifact(&artifact_path, &artifact)?;

    let readback = read_artifact(&artifact_path)?;
    assert_eq!(readback.issue, 1200);
    assert_eq!(readback.happy_path.probe.fixture.gemm_shape_mkn, [2, 3, 2]);

    artifact.source_truth_readback = Some(SourceTruthReadback {
        artifact_bytes: file_len(&artifact_path),
        backend_requested: readback.backend_requested,
        gemm_actual: readback.happy_path.probe.gemm.actual.clone(),
        quant_levels: vec![
            readback.happy_path.quant_bits8.encoded_level,
            readback.happy_path.quant_mxfp8.encoded_level,
            readback.happy_path.quant_mxfp4.encoded_level,
        ],
    });
    write_artifact(&artifact_path, &artifact)?;

    let final_readback = read_artifact(&artifact_path)?;
    let proof = final_readback
        .source_truth_readback
        .as_ref()
        .expect("readback summary must be persisted");
    println!(
        "FSV_SOURCE_OF_TRUTH_READBACK path={} bytes={} backend={:?} gemm={:?} quant_levels={:?}",
        artifact_path.display(),
        file_len(&artifact_path),
        proof.backend_requested,
        proof.gemm_actual,
        proof.quant_levels
    );
    Ok(())
}

#[derive(Debug, Deserialize, Serialize)]
struct ManualFsvArtifact {
    issue: u32,
    source_of_truth: String,
    backend_requested: ForgeComputeBackend,
    happy_path: HappyPath,
    source_truth_readback: Option<SourceTruthReadback>,
}

#[derive(Debug, Deserialize, Serialize)]
struct HappyPath {
    probe: ForgeComputeProbeReport,
    quant_bits8: ForgeQuantizationReport,
    quant_mxfp8: ForgeQuantizationReport,
    quant_mxfp4: ForgeQuantizationReport,
}

#[derive(Debug, Deserialize, Serialize)]
struct SourceTruthReadback {
    artifact_bytes: u64,
    backend_requested: ForgeComputeBackend,
    gemm_actual: Vec<f32>,
    quant_levels: Vec<QuantLevel>,
}

fn requested_backend() -> Result<ForgeComputeBackend, EngineError> {
    match env::var("LITD_FORGE_BACKEND")
        .unwrap_or_else(|_| "cuda".to_string())
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "cpu" => Ok(ForgeComputeBackend::Cpu),
        "cuda" => Ok(ForgeComputeBackend::Cuda),
        other => Err(EngineError::ForgeInvalidConfig {
            field: "LITD_FORGE_BACKEND".to_string(),
            reason: format!("expected 'cpu' or 'cuda', got '{other}'"),
        }),
    }
}

fn artifact_path() -> PathBuf {
    env::var("LITD_FORGE_FSV_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| Path::new("target/fsv/issue1200_forge_compute/manual-fsv.json").into())
}

fn write_artifact(
    path: &Path,
    artifact: &ManualFsvArtifact,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, serde_json::to_vec_pretty(artifact)?)?;
    Ok(())
}

fn read_artifact(path: &Path) -> Result<ManualFsvArtifact, Box<dyn std::error::Error>> {
    let bytes = fs::read(path)?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn file_len(path: &Path) -> u64 {
    fs::metadata(path)
        .map(|metadata| metadata.len())
        .unwrap_or(0)
}
