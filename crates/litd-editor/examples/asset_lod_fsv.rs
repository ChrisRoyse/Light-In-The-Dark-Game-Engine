use litd_hash::sha256_hex;
use std::fs;

use litd_editor::{
    asset_lod::{
        AssetLodSettings, build_asset_lod_product, read_asset_lod_product,
        validate_asset_lod_product, write_asset_lod_product,
    },
    asset_products::product_from_vault_record,
    asset_vault::{AssetVaultCatalog, AssetVaultRecord},
};
use serde_json::json;

const MOUNTAINSIDE_GLTF: &str = "sources/polyhaven/models/mountainside/2k/mountainside_2k.gltf";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let (fsv_run, root) = litd_editor::fsv_support::artifact_dir_from_env(
        "LITD_ISSUE1102_FSV_ROOT",
        "issue1102_asset_lod",
        "manual",
    )?;
    let product = product_from_vault_record(&real_record(MOUNTAINSIDE_GLTF)?)?;
    let lod_dir = root.join("lod-buffers");
    let manifest_path = root.join("asset-lod-product.json");
    let artifact_path = root.join("asset-lod-readback.json");

    println!(
        "happy before source={} sha={} output_dir={}",
        product.source_relative_path,
        product.source_sha256,
        lod_dir.display()
    );
    let lod = build_asset_lod_product(&product, AssetLodSettings::default(), &lod_dir)?;
    let manifest_bytes = write_asset_lod_product(&manifest_path, &lod)?;
    let parsed = read_asset_lod_product(&manifest_path)?;
    if parsed != lod {
        return Err("LOD manifest readback mismatch".into());
    }
    println!(
        "happy after levels={} source_triangles={} lod_triangles={:?} manifest_sha={}",
        parsed.levels.len(),
        parsed.source_triangle_count,
        parsed
            .levels
            .iter()
            .map(|level| level.output_triangle_count)
            .collect::<Vec<_>>(),
        sha256_hex(&manifest_bytes)
    );

    validate_asset_lod_product(&parsed)?;
    let artifact = json!({
        "issue": 1102,
        "source_of_truth": "local-asset-vault physical glTF file plus generated LOD index buffers and manifest JSON read back from disk",
        "manifest_path": manifest_path,
        "manifest_sha256": sha256_hex(&manifest_bytes),
        "happy_path": parsed
    });
    let artifact_bytes = serde_json::to_vec_pretty(&artifact)?;
    fs::write(&artifact_path, &artifact_bytes)?;
    let artifact_readback = fs::read(&artifact_path)?;
    if artifact_readback != artifact_bytes {
        return Err("artifact readback mismatch".into());
    }
    let report_readback = fsv_run.record_json_file(&artifact_path)?;
    println!(
        "wrote issue1102 asset LOD FSV artifact={} bytes={} sha256={}",
        artifact_path.display(),
        artifact_readback.len(),
        report_readback.sha256
    );
    Ok(())
}

fn real_record(relative_path: &str) -> Result<AssetVaultRecord, Box<dyn std::error::Error>> {
    AssetVaultCatalog::load_default_cached()?
        .records()
        .iter()
        .find(|record| record.relative_path == relative_path)
        .cloned()
        .ok_or_else(|| format!("missing real asset vault record {relative_path}").into())
}
