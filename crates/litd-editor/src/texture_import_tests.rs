use std::{fs, path::PathBuf};

use sha2::{Digest, Sha256};

use super::*;
use crate::asset_vault::{AssetVaultCatalog, AssetVaultRecord};

const REAL_PNG: &str = "extracted/kenney/game-kit/tiny-dungeon/Tiles/tile_0000.png";
const REAL_JPG: &str = "sources/quaternius/game-kit/junkfood/Blender/Textures/CupcakeTexture.jpg";
const REAL_NORMAL_PNG: &str = "extracted/quaternius/manual-game-kit/universalbasecharacters/Universal_Base_Characters_Standard/Universal_Base_Characters_Standard/Base_Characters/Textures/T_Eye_Normal.png";
const REAL_AUDIO: &str = "extracted/kenney/audio/rpg-audio/Audio/footstep00.ogg";

#[test]
fn imports_real_png_and_jpg_to_basis_and_bc7() {
    let catalog = AssetVaultCatalog::load_default_cached().unwrap();
    let png_record = real_record(&catalog, REAL_PNG);
    let jpg_record = real_record(&catalog, REAL_JPG);
    let normal_record = real_record(&catalog, REAL_NORMAL_PNG);

    let png = import_texture_asset(&png_record, TextureRole::UiSprite).unwrap();
    let jpg = import_texture_asset(&jpg_record, TextureRole::BaseColor).unwrap();
    let normal = import_texture_asset(&normal_record, TextureRole::Normal).unwrap();

    assert_eq!(
        png.receipt.source_sha256,
        file_sha256(&png_record.absolute_path)
    );
    assert_eq!(
        jpg.receipt.source_sha256,
        file_sha256(&jpg_record.absolute_path)
    );
    assert_eq!(
        normal.receipt.source_sha256,
        file_sha256(&normal_record.absolute_path)
    );
    assert_eq!(png.receipt.source_format, "png");
    assert_eq!(jpg.receipt.source_format, "jpeg");
    assert_eq!(normal.receipt.source_format, "png");
    assert_eq!(png.receipt.color_space, TextureColorSpace::Srgb);
    assert_eq!(jpg.receipt.color_space, TextureColorSpace::Srgb);
    assert_eq!(normal.receipt.color_space, TextureColorSpace::Linear);
    assert!(png.receipt.width > 0 && png.receipt.height > 0);
    assert!(jpg.receipt.width > 0 && jpg.receipt.height > 0);
    assert!(normal.receipt.width > 0 && normal.receipt.height > 0);
    assert_eq!(
        png.receipt.decoded_rgba8_bytes,
        (png.receipt.width * png.receipt.height * 4) as usize
    );
    assert_eq!(
        jpg.receipt.decoded_rgba8_bytes,
        (jpg.receipt.width * jpg.receipt.height * 4) as usize
    );
    assert!(png.receipt.basis_bytes > 0);
    assert!(jpg.receipt.basis_bytes > 0);
    assert!(normal.receipt.basis_bytes > 0);
    assert_eq!(normal.receipt.basis_container_format, "UASTC4x4");
    assert_eq!(
        png.receipt.gpu_transcode_bytes,
        expected_bc7_bytes(png.receipt.width, png.receipt.height).unwrap()
    );
    assert_eq!(
        jpg.receipt.gpu_transcode_bytes,
        expected_bc7_bytes(jpg.receipt.width, jpg.receipt.height).unwrap()
    );
    assert_eq!(png.receipt.gpu_transcode_format, "BC7_RGBA");
    assert_eq!(jpg.receipt.gpu_transcode_format, "BC7_RGBA");
    assert_eq!(normal.receipt.gpu_transcode_format, "BC7_RGBA");
    println!(
        "issue1100 import happy png={} dims={}x{} source_bytes={} decoded_bytes={} basis={} bc7={} basis_sha={} bc7_sha={} jpg={} dims={}x{} source_bytes={} decoded_bytes={} basis={} bc7={} basis_sha={} bc7_sha={} normal={} dims={}x{} source_bytes={} decoded_bytes={} basis_format={} basis={} bc7={} basis_sha={} bc7_sha={}",
        png.receipt.source_relative_path,
        png.receipt.width,
        png.receipt.height,
        png.receipt.source_bytes,
        png.receipt.decoded_rgba8_bytes,
        png.receipt.basis_bytes,
        png.receipt.gpu_transcode_bytes,
        png.receipt.basis_sha256,
        png.receipt.gpu_transcode_sha256,
        jpg.receipt.source_relative_path,
        jpg.receipt.width,
        jpg.receipt.height,
        jpg.receipt.source_bytes,
        jpg.receipt.decoded_rgba8_bytes,
        jpg.receipt.basis_bytes,
        jpg.receipt.gpu_transcode_bytes,
        jpg.receipt.basis_sha256,
        jpg.receipt.gpu_transcode_sha256,
        normal.receipt.source_relative_path,
        normal.receipt.width,
        normal.receipt.height,
        normal.receipt.source_bytes,
        normal.receipt.decoded_rgba8_bytes,
        normal.receipt.basis_container_format,
        normal.receipt.basis_bytes,
        normal.receipt.gpu_transcode_bytes,
        normal.receipt.basis_sha256,
        normal.receipt.gpu_transcode_sha256
    );
}

#[test]
fn atlas_and_artifacts_are_written_and_read_back_from_disk() {
    let catalog = AssetVaultCatalog::load_default_cached().unwrap();
    let png =
        import_texture_asset(&real_record(&catalog, REAL_PNG), TextureRole::UiSprite).unwrap();
    let jpg =
        import_texture_asset(&real_record(&catalog, REAL_JPG), TextureRole::BaseColor).unwrap();
    let normal =
        import_texture_asset(&real_record(&catalog, REAL_NORMAL_PNG), TextureRole::Normal).unwrap();
    let textures = vec![png, jpg, normal];
    let atlas = build_texture_atlas(
        &textures,
        TextureAtlasSettings {
            tile_size: 64,
            columns: 3,
            max_size: 256,
        },
    )
    .unwrap();

    assert_eq!(atlas.receipt.texture_count, 3);
    assert_eq!(atlas.receipt.width, 192);
    assert_eq!(atlas.receipt.height, 64);
    assert_eq!(atlas.receipt.placements.len(), 3);
    assert_eq!(atlas.receipt.rgba8_bytes, 192 * 64 * 4);
    assert_eq!(atlas.receipt.rgba8_sha256, sha256_hex(&atlas.rgba8));

    let root = test_dir("issue1100_texture_import_artifacts");
    if root.exists() {
        fs::remove_dir_all(&root).unwrap();
    }
    let before_exists = root.exists();
    let artifacts = write_texture_import_artifacts(&root, &textures, &atlas).unwrap();
    let manifest_bytes = fs::read(&artifacts.manifest_path).unwrap();
    let atlas_bytes = fs::read(&artifacts.atlas_path).unwrap();
    let manifest: TextureImportManifest = serde_json::from_slice(&manifest_bytes).unwrap();

    assert!(!before_exists);
    assert_eq!(manifest.textures.len(), 3);
    assert_eq!(manifest.atlas.rgba8_sha256, atlas.receipt.rgba8_sha256);
    assert_eq!(artifacts.manifest_sha256, sha256_hex(&manifest_bytes));
    assert_eq!(artifacts.atlas_sha256, sha256_hex(&atlas_bytes));
    assert_eq!(artifacts.texture_files.len(), 6);
    for file in &artifacts.texture_files {
        let bytes = fs::read(&file.path).unwrap();
        assert_eq!(file.bytes, bytes.len());
        assert_eq!(file.sha256, sha256_hex(&bytes));
    }
    println!(
        "issue1100 atlas artifacts before_exists={} after_manifest={} manifest_sha={} atlas={} atlas_bytes={} atlas_sha={} texture_files={}",
        before_exists,
        artifacts.manifest_path,
        artifacts.manifest_sha256,
        artifacts.atlas_path,
        artifacts.atlas_bytes,
        artifacts.atlas_sha256,
        artifacts.texture_files.len()
    );
}

#[test]
fn invalid_texture_inputs_fail_loud_without_source_mutation() {
    let catalog = AssetVaultCatalog::load_default_cached().unwrap();
    let audio = real_record(&catalog, REAL_AUDIO);
    let png = real_record(&catalog, REAL_PNG);
    let before_audio = file_sha256(&audio.absolute_path);
    let before_png = file_sha256(&png.absolute_path);

    let audio_error = import_texture_asset(&audio, TextureRole::BaseColor)
        .unwrap_err()
        .to_string();
    assert!(audio_error.contains("editor.texture_import.source.extension"));

    let mut png_as_ktx2 = png.clone();
    png_as_ktx2.relative_path =
        "extracted/kenney/game-kit/tiny-dungeon/Tiles/tile_0000.ktx2".to_string();
    let ktx2_error = validate_ktx2_texture_record(&png_as_ktx2)
        .unwrap_err()
        .to_string();
    assert!(ktx2_error.contains("editor.texture_import.ktx2.parse"));

    let atlas_error = build_texture_atlas(&[], TextureAtlasSettings::default())
        .unwrap_err()
        .to_string();
    assert!(atlas_error.contains("editor.texture_import.atlas.inputs"));

    let after_audio = file_sha256(&audio.absolute_path);
    let after_png = file_sha256(&png.absolute_path);
    assert_eq!(before_audio, after_audio);
    assert_eq!(before_png, after_png);
    println!(
        "issue1100 edges audio_before={} audio_after={} audio_error={} png_before={} png_after={} ktx2_error={} atlas_error={}",
        before_audio, after_audio, audio_error, before_png, after_png, ktx2_error, atlas_error
    );
}

fn real_record(catalog: &AssetVaultCatalog, relative_path: &str) -> AssetVaultRecord {
    catalog
        .records()
        .iter()
        .find(|record| record.relative_path == relative_path)
        .cloned()
        .unwrap_or_else(|| panic!("missing real vault record {relative_path}"))
}

fn test_dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("fsv")
        .join(name)
}

fn file_sha256(path: &std::path::Path) -> String {
    sha256_hex(&fs::read(path).unwrap())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}
