use litd_hash::sha256_hex;
use std::{fs, io, path::PathBuf};

use litd_editor::{
    asset_store::{AudioAsset, ContentAddressedAssetStore, MeshAsset, TextureAsset},
    asset_vault::{AssetVaultCatalog, AssetVaultRecord},
};
use serde_json::json;

const MESH_GLB: &str = "extracted/kenney/game-kit/mini-dungeon/Models/GLB_format/gate.glb";
const TEXTURE_PNG: &str = "sources/kaykit/game-kit/KayKit-Dungeon-Remastered-1.0/addons/kaykit_dungeon_remastered/Assets/texture/dungeon_texture.png";
const AUDIO_OGG: &str = "extracted/kenney/audio/rpg-audio/Audio/footstep00.ogg";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let (fsv_run, root) = litd_editor::fsv_support::artifact_dir_from_env(
        "LITD_EDITOR_ASSET_STORE_FSV_ROOT",
        "issue1101_asset_store",
        "manual",
    )?;
    let artifact_path = root.join("asset_store_readback.json");
    let stats_path = root.join("stats.txt");

    let store = ContentAddressedAssetStore::load_default_cached()?;
    let catalog = store.catalog();
    let mesh = real_record(catalog, MESH_GLB)?;
    let texture = real_record(catalog, TEXTURE_PNG)?;
    let audio = real_record(catalog, AUDIO_OGG)?;
    let before_state = source_truth_state(catalog, &artifact_path)?;

    let mesh_handle = store.handle_for_record::<MeshAsset>(&mesh)?;
    let texture_handle = store.handle_for_record::<TextureAsset>(&texture)?;
    let audio_handle = store.handle_for_record::<AudioAsset>(&audio)?;

    let mesh_receipt = store.load(mesh_handle.clone())?;
    let texture_receipt = store.load_background(texture_handle.clone()).join()?;
    let audio_receipt = store.load_background(audio_handle.clone()).join()?;

    let after_happy_state = source_truth_state(catalog, &artifact_path)?;

    let artifact = json!({
        "issue": 1101,
        "source_of_truth": "local-asset-vault manifests and physical files plus generated asset_store_readback.json",
        "source_before": before_state,
        "source_after_happy": after_happy_state,
        "mesh": receipt_json(&mesh, mesh_handle.handle_id(), &mesh_receipt.verified_sha256, mesh_receipt.bytes_read, mesh_receipt.loaded_on_background_thread),
        "texture": receipt_json(&texture, texture_handle.handle_id(), &texture_receipt.verified_sha256, texture_receipt.bytes_read, texture_receipt.loaded_on_background_thread),
        "audio": receipt_json(&audio, audio_handle.handle_id(), &audio_receipt.verified_sha256, audio_receipt.bytes_read, audio_receipt.loaded_on_background_thread)
    });
    write_json(&artifact_path, &artifact)?;
    let _artifact_readback = fs::read(&artifact_path)?;
    let report_readback = fsv_run.record_json_file(&artifact_path)?;
    let after_artifact_state = source_truth_state(catalog, &artifact_path)?;

    fs::write(
        &stats_path,
        format!(
            "issue=1101\n\
             source_of_truth=local-asset-vault manifests, physical asset bytes, and asset_store_readback.json\n\
             before_state={}\n\
             after_happy_state={}\n\
             after_artifact_state={}\n\
             artifact_path={}\n\
             artifact_sha256={}\n\
             mesh_handle={}\n\
             mesh_path={}\n\
             mesh_sha256={}\n\
             mesh_verified_sha256={}\n\
             mesh_bytes={}\n\
             mesh_background={}\n\
             texture_handle={}\n\
             texture_path={}\n\
             texture_sha256={}\n\
             texture_verified_sha256={}\n\
             texture_bytes={}\n\
             texture_background={}\n\
             audio_handle={}\n\
             audio_path={}\n\
             audio_sha256={}\n\
             audio_verified_sha256={}\n\
             audio_bytes={}\n\
             audio_background={}\n"
            before_state,
            after_happy_state,
            after_artifact_state,
            artifact_path.display(),
            report_readback.sha256,
            mesh_handle.handle_id(),
            mesh.relative_path,
            mesh.sha256,
            mesh_receipt.verified_sha256,
            mesh_receipt.bytes_read,
            mesh_receipt.loaded_on_background_thread,
            texture_handle.handle_id(),
            texture.relative_path,
            texture.sha256,
            texture_receipt.verified_sha256,
            texture_receipt.bytes_read,
            texture_receipt.loaded_on_background_thread,
            audio_handle.handle_id(),
            audio.relative_path,
            audio.sha256,
            audio_receipt.verified_sha256,
            audio_receipt.bytes_read,
            audio_receipt.loaded_on_background_thread,
        ),
    )?;
    println!(
        "wrote issue1101 asset store FSV stats to {}",
        stats_path.display()
    );
    Ok(())
}

fn source_truth_state(
    catalog: &AssetVaultCatalog,
    artifact_path: &PathBuf,
) -> Result<String, Box<dyn std::error::Error>> {
    let mesh = real_record(catalog, MESH_GLB)?;
    let texture = real_record(catalog, TEXTURE_PNG)?;
    let audio = real_record(catalog, AUDIO_OGG)?;
    Ok(format!(
        "records={};usable={};mesh={}:{}:{};texture={}:{}:{};audio={}:{}:{};artifact={}:{}",
        catalog.record_count(),
        catalog.usable_record_count(),
        mesh.bytes_on_disk,
        mesh.sha256,
        file_sha256(&mesh.absolute_path)?,
        texture.bytes_on_disk,
        texture.sha256,
        file_sha256(&texture.absolute_path)?,
        audio.bytes_on_disk,
        audio.sha256,
        file_sha256(&audio.absolute_path)?,
        artifact_path.exists(),
        if artifact_path.exists() {
            file_sha256(artifact_path)?
        } else {
            "absent".to_string()
        }
    ))
}

fn receipt_json(
    record: &AssetVaultRecord,
    handle_id: &str,
    verified_sha256: &str,
    bytes_read: u64,
    loaded_on_background_thread: bool,
) -> serde_json::Value {
    json!({
        "handle_id": handle_id,
        "relative_path": record.relative_path,
        "manifest_sha256": record.sha256,
        "verified_sha256": verified_sha256,
        "manifest_bytes": record.bytes_on_disk,
        "bytes_read": bytes_read,
        "loaded_on_background_thread": loaded_on_background_thread
    })
}

fn real_record(
    catalog: &AssetVaultCatalog,
    relative_path: &str,
) -> Result<AssetVaultRecord, Box<dyn std::error::Error>> {
    catalog
        .records()
        .iter()
        .find(|record| record.relative_path == relative_path)
        .cloned()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("missing real vault record {relative_path}"),
            )
            .into()
        })
}

fn write_json(path: &PathBuf, value: &serde_json::Value) -> Result<(), Box<dyn std::error::Error>> {
    fs::write(path, serde_json::to_vec_pretty(value)?)?;
    Ok(())
}

fn file_sha256(path: &PathBuf) -> Result<String, Box<dyn std::error::Error>> {
    Ok(sha256_hex(&fs::read(path)?))
}
