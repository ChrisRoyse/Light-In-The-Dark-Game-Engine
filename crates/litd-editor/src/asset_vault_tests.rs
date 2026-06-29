use std::{fs, path::PathBuf};

use super::*;

#[test]
fn default_catalog_matches_real_local_vault_state() {
    let catalog = AssetVaultCatalog::load_default().unwrap();
    let download_record_count = catalog.download_source_counts.values().sum::<usize>();

    assert!(catalog.record_count() >= 10_700);
    assert!(download_record_count >= 6_271);
    assert!(catalog.record_count() - download_record_count >= 4_491);
    assert!(catalog.download_source_count("kaykit") >= 5_295);
    assert!(catalog.download_source_count("quaternius") >= 290);
    assert!(catalog.download_source_count("kenney") >= 14);
    assert!(catalog.usable_record_count() >= 8_000);
    assert!(catalog.records().iter().any(|record| {
        record.status.as_deref() == Some("copied_from_manual_acquisition")
            && record.source == "quaternius"
            && record.absolute_path.exists()
    }));
    assert!(
        catalog
            .download_source_summary_line()
            .contains("kaykit=5295")
    );
    assert!(
        catalog
            .manifest_summary_line()
            .contains("asset_intake_manifest.jsonl")
    );
    let coverage = catalog.coverage_summary().unwrap();
    assert_eq!(
        coverage.issue1242_p0_status,
        "issue1242_p0_asset_foundation_ok"
    );
    assert_eq!(coverage.record_types, "download=15207,extraction=9218");
    assert!(coverage.asset_types.contains("audio=216"));
    assert!(coverage.asset_types.contains("game-kit=23461"));
    assert!(coverage.asset_types.contains("material=36"));
    assert!(coverage.asset_types.contains("model=228"));
    assert!(coverage.asset_types.contains("surface=450"));
    assert!(coverage.asset_types.contains("terrain=33"));
    assert_eq!(coverage.licenses, "CC0-1.0=24425");
    assert!(coverage.download_bytes_on_disk >= 10 * 1024 * 1024 * 1024);
    assert!(coverage.extraction_bytes_on_disk >= 2 * 1024 * 1024 * 1024);
    println!(
        "happy_path records={} downloads={} usable={} sources={} record_types={} asset_types={} licenses={} download_bytes={} extraction_bytes={} p0_status={}",
        catalog.record_count(),
        download_record_count,
        catalog.usable_record_count(),
        catalog.download_source_summary_line(),
        coverage.record_types,
        coverage.asset_types,
        coverage.licenses,
        coverage.download_bytes_on_disk,
        coverage.extraction_bytes_on_disk,
        coverage.issue1242_p0_status
    );
}

#[test]
fn default_catalog_contains_real_kenney_audio_corpus() {
    let catalog = AssetVaultCatalog::load_default().unwrap();
    let expected_paths = [
        "extracted/kenney/audio/rpg-audio/Audio/footstep00.ogg",
        "extracted/kenney/audio/interface-sounds/Audio/click_001.ogg",
        "extracted/kenney/audio/rpg-audio/Preview.ogg",
        "extracted/kenney/audio/ui-audio/Audio/click1.ogg",
    ];

    assert!(catalog.asset_type_count("audio") >= 216);
    for relative_path in expected_paths {
        let record = catalog
            .records()
            .iter()
            .find(|record| record.relative_path == relative_path)
            .unwrap_or_else(|| panic!("missing Kenney audio record {relative_path}"));
        assert_eq!(record.source, "kenney");
        assert_eq!(record.asset_type, "audio");
        assert_eq!(record.license, "CC0-1.0");
        assert!(record.is_editor_usable());
        assert!(record.absolute_path.exists());
        assert!(record.bytes_on_disk > 0);
        assert_eq!(record.sha256.len(), 64);
    }
}

#[test]
fn verified_download_status_contract_is_strict() {
    assert!(is_verified_download_status(Some("downloaded")));
    assert!(is_verified_download_status(Some("existing_verified")));
    assert!(is_verified_download_status(Some(
        "copied_from_manual_acquisition"
    )));
    assert!(!is_verified_download_status(None));
    assert!(!is_verified_download_status(Some("manual_unverified")));
}

#[test]
fn editor_palette_contains_real_kaykit_and_quaternius_files() {
    let catalog = AssetVaultCatalog::load_default().unwrap();
    let palette = catalog.editor_palette_records(64);

    assert_eq!(palette.len(), 64);
    assert!(palette.iter().any(|record| record.source == "kaykit"));
    assert!(palette.iter().any(|record| record.source == "quaternius"));
    assert!(palette.iter().all(|record| record.is_editor_usable()));
    assert!(palette.iter().all(|record| record.absolute_path.exists()));
    assert!(palette.iter().any(|record| {
        record
            .relative_path
            .to_ascii_lowercase()
            .contains("dungeon")
    }));
    println!(
        "palette first={} second={} len={}",
        palette[0].relative_path,
        palette[1].relative_path,
        palette.len()
    );
}

#[test]
fn missing_manifest_path_fails_loud() {
    let path = temp_manifest_path("missing");
    println!("edge=missing before_exists={}", path.exists());
    let error = AssetVaultCatalog::load_from_manifest(&path, "download")
        .unwrap_err()
        .to_string();

    assert!(error.contains("editor.asset_vault.manifest.path"));
    assert!(error.contains("manifest does not exist"));
    println!(
        "edge=missing after_exists={} error={}",
        path.exists(),
        error
    );
}

#[test]
fn empty_manifest_fails_loud() {
    let path = temp_manifest_path("empty");
    println!("edge=empty before_exists={}", path.exists());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "").unwrap();

    let error = AssetVaultCatalog::load_from_manifest(&path, "download")
        .unwrap_err()
        .to_string();

    assert!(error.contains("editor.asset_vault.manifest.records"));
    assert!(error.contains("manifest is empty"));
    println!(
        "edge=empty after_exists={} bytes={} error={}",
        path.exists(),
        fs::metadata(&path).unwrap().len(),
        error
    );
    fs::remove_file(path).unwrap();
}

#[test]
fn bad_json_manifest_fails_loud_with_line_number() {
    let path = temp_manifest_path("bad-json");
    println!("edge=bad_json before_exists={}", path.exists());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "{not-json}\n").unwrap();

    let error = AssetVaultCatalog::load_from_manifest(&path, "download")
        .unwrap_err()
        .to_string();

    assert!(error.contains("editor.asset_vault.manifest.json"));
    assert!(error.contains(":1 invalid JSONL"));
    println!(
        "edge=bad_json after_exists={} bytes={} error={}",
        path.exists(),
        fs::metadata(&path).unwrap().len(),
        error
    );
    fs::remove_file(path).unwrap();
}

fn temp_manifest_path(name: &str) -> PathBuf {
    std::env::temp_dir()
        .join("litd-editor-asset-vault-tests")
        .join("manifests")
        .join(format!("{name}-{}.jsonl", std::process::id()))
}
