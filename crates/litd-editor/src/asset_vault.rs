use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
    sync::{Arc, OnceLock},
};

use litd_engine::EngineError;
use serde::Deserialize;

static DEFAULT_CATALOG: OnceLock<Result<Arc<AssetVaultCatalog>, String>> = OnceLock::new();
const VERIFIED_DOWNLOAD_STATUSES: &[&str] = &[
    "downloaded",
    "existing_verified",
    "copied_from_manual_acquisition",
];

#[derive(Debug, Clone)]
pub struct AssetVaultCatalog {
    manifest_paths: Vec<PathBuf>,
    records: Vec<AssetVaultRecord>,
    download_source_counts: BTreeMap<String, usize>,
}

#[derive(Debug, Clone)]
pub struct AssetVaultRecord {
    pub record_type: String,
    pub source: String,
    pub asset_id: String,
    pub asset_type: String,
    pub title: String,
    pub license: String,
    pub license_url: String,
    pub source_url: String,
    pub relative_path: String,
    pub absolute_path: PathBuf,
    pub bytes_on_disk: u64,
    pub sha256: String,
    pub status: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawAssetVaultRecord {
    record_type: Option<String>,
    source: Option<String>,
    asset_id: Option<String>,
    asset_type: Option<String>,
    title: Option<String>,
    license: Option<String>,
    license_url: Option<String>,
    source_url: Option<String>,
    relative_path: Option<String>,
    absolute_path: Option<String>,
    bytes_on_disk: Option<u64>,
    sha256: Option<String>,
    status: Option<String>,
}

impl AssetVaultCatalog {
    pub fn load_default_cached() -> Result<Arc<Self>, EngineError> {
        let result = DEFAULT_CATALOG.get_or_init(|| {
            Self::load_default()
                .map(Arc::new)
                .map_err(|error| error.to_string())
        });
        match result {
            Ok(catalog) => Ok(catalog.clone()),
            Err(reason) => asset_vault_error("default_catalog", reason.clone()),
        }
    }

    pub fn load_default() -> Result<Self, EngineError> {
        let paths = Self::default_manifest_paths();
        let mut records = load_manifest_records(&paths[0], "download")?;
        records.extend(load_manifest_records(&paths[1], "extraction")?);
        Self::from_records(paths, records)
    }

    pub fn load_from_manifest(
        path: impl AsRef<Path>,
        expected_record_type: &str,
    ) -> Result<Self, EngineError> {
        let path = path.as_ref().to_path_buf();
        let records = load_manifest_records(&path, expected_record_type)?;
        Self::from_records(vec![path], records)
    }

    pub fn default_manifest_paths() -> Vec<PathBuf> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("local-asset-vault")
            .join("manifests");
        vec![
            root.join("asset_intake_manifest.jsonl"),
            root.join("asset_extraction_manifest.jsonl"),
        ]
    }

    pub fn record_count(&self) -> usize {
        self.records.len()
    }

    pub fn records(&self) -> &[AssetVaultRecord] {
        &self.records
    }

    pub fn download_source_count(&self, source: &str) -> usize {
        self.download_source_counts
            .get(source)
            .copied()
            .unwrap_or(0)
    }

    pub fn usable_record_count(&self) -> usize {
        self.records
            .iter()
            .filter(|record| record.is_editor_usable())
            .count()
    }

    pub fn download_source_summary_line(&self) -> String {
        summary_line(&self.download_source_counts)
    }

    pub fn manifest_summary_line(&self) -> String {
        self.manifest_paths
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join(";")
    }

    pub fn editor_palette_records(&self, limit: usize) -> Vec<&AssetVaultRecord> {
        let mut records = self
            .records
            .iter()
            .filter(|record| record.is_editor_usable())
            .collect::<Vec<_>>();
        records.sort_by(|a, b| {
            record_score(b)
                .cmp(&record_score(a))
                .then_with(|| a.source.cmp(&b.source))
                .then_with(|| a.relative_path.cmp(&b.relative_path))
        });
        let mut selected = Vec::new();
        let mut selected_paths = BTreeSet::new();
        for source in ["quaternius", "kaykit", "kenney", "polyhaven", "ambientcg"] {
            for record in records
                .iter()
                .copied()
                .filter(|record| record.source == source)
                .take(2)
            {
                push_unique_record(limit, record, &mut selected, &mut selected_paths);
            }
        }
        for record in records {
            push_unique_record(limit, record, &mut selected, &mut selected_paths);
        }
        selected
    }

    fn from_records(
        manifest_paths: Vec<PathBuf>,
        records: Vec<AssetVaultRecord>,
    ) -> Result<Self, EngineError> {
        if records.is_empty() {
            return asset_vault_error("manifest.records", "no asset records were loaded");
        }
        let mut download_source_counts = BTreeMap::new();
        for record in &records {
            match record.record_type.as_str() {
                "download" => {
                    *download_source_counts
                        .entry(record.source.clone())
                        .or_insert(0) += 1;
                }
                "extraction" => {}
                other => {
                    return asset_vault_error(
                        "manifest.record_type",
                        format!("unsupported record_type '{other}'"),
                    );
                }
            }
        }
        Ok(Self {
            manifest_paths,
            records,
            download_source_counts,
        })
    }
}

fn push_unique_record<'a>(
    limit: usize,
    record: &'a AssetVaultRecord,
    selected: &mut Vec<&'a AssetVaultRecord>,
    selected_paths: &mut BTreeSet<String>,
) {
    if selected.len() < limit && selected_paths.insert(record.relative_path.clone()) {
        selected.push(record);
    }
}

impl AssetVaultRecord {
    pub fn is_editor_usable(&self) -> bool {
        let extension = Path::new(&self.relative_path)
            .extension()
            .and_then(|value| value.to_str())
            .map(|value| value.to_ascii_lowercase());
        matches!(
            extension.as_deref(),
            Some("fbx" | "obj" | "glb" | "gltf" | "png" | "jpg" | "jpeg")
        )
    }

    pub fn file_stem(&self) -> String {
        Path::new(&self.relative_path)
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or(&self.asset_id)
            .to_string()
    }
}

fn load_manifest_records(
    path: &Path,
    expected_record_type: &str,
) -> Result<Vec<AssetVaultRecord>, EngineError> {
    if !path.exists() {
        return asset_vault_error(
            "manifest.path",
            format!("manifest does not exist: {}", path.display()),
        );
    }
    let text = fs::read_to_string(path).map_err(|error| EngineError::UiRenderInvalidConfig {
        field: "editor.asset_vault.manifest.read".to_string(),
        reason: format!("failed to read {}: {error}", path.display()),
    })?;
    if text.trim().is_empty() {
        return asset_vault_error(
            "manifest.records",
            format!("manifest is empty: {}", path.display()),
        );
    }
    let vault_root =
        path.parent()
            .and_then(Path::parent)
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.asset_vault.manifest.root".to_string(),
                reason: format!(
                    "manifest is not under a vault manifests directory: {}",
                    path.display()
                ),
            })?;
    let vault_root =
        fs::canonicalize(vault_root).map_err(|error| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_vault.manifest.root".to_string(),
            reason: format!("failed to canonicalize {}: {error}", vault_root.display()),
        })?;
    let mut records = Vec::new();
    for (line_index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let raw = serde_json::from_str::<RawAssetVaultRecord>(line).map_err(|error| {
            EngineError::UiRenderInvalidConfig {
                field: "editor.asset_vault.manifest.json".to_string(),
                reason: format!(
                    "{}:{} invalid JSONL: {error}",
                    path.display(),
                    line_index + 1
                ),
            }
        })?;
        let record = build_record(path, line_index + 1, raw, expected_record_type)?;
        validate_record(path, line_index + 1, &vault_root, &record)?;
        records.push(record);
    }
    if records.is_empty() {
        return asset_vault_error(
            "manifest.records",
            format!("manifest has no nonblank records: {}", path.display()),
        );
    }
    Ok(records)
}

fn build_record(
    path: &Path,
    line: usize,
    raw: RawAssetVaultRecord,
    expected_record_type: &str,
) -> Result<AssetVaultRecord, EngineError> {
    let record_type = required(raw.record_type, path, line, "record_type")?;
    if record_type != expected_record_type {
        return asset_vault_error(
            "manifest.record_type",
            format!(
                "{}:{line} expected record_type '{expected_record_type}', found '{record_type}'",
                path.display()
            ),
        );
    }
    Ok(AssetVaultRecord {
        record_type,
        source: required(raw.source, path, line, "source")?,
        asset_id: required(raw.asset_id, path, line, "asset_id")?,
        asset_type: required(raw.asset_type, path, line, "asset_type")?,
        title: required(raw.title, path, line, "title")?,
        license: required(raw.license, path, line, "license")?,
        license_url: required(raw.license_url, path, line, "license_url")?,
        source_url: required(raw.source_url, path, line, "source_url")?,
        relative_path: required(raw.relative_path, path, line, "relative_path")?,
        absolute_path: PathBuf::from(required(raw.absolute_path, path, line, "absolute_path")?),
        bytes_on_disk: raw
            .bytes_on_disk
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.asset_vault.manifest.bytes_on_disk".to_string(),
                reason: format!("{}:{line} missing bytes_on_disk", path.display()),
            })?,
        sha256: required(raw.sha256, path, line, "sha256")?,
        status: raw.status,
    })
}

fn validate_record(
    manifest_path: &Path,
    line: usize,
    vault_root: &Path,
    record: &AssetVaultRecord,
) -> Result<(), EngineError> {
    if record.record_type == "download" && !is_verified_download_status(record.status.as_deref()) {
        return asset_vault_error(
            "manifest.status",
            format!(
                "{}:{line} download record status {:?} is not one of verified statuses {}",
                manifest_path.display(),
                record.status,
                VERIFIED_DOWNLOAD_STATUSES.join(",")
            ),
        );
    }
    if record.license != "CC0-1.0" {
        return asset_vault_error(
            "manifest.license",
            format!(
                "{}:{line} expected CC0-1.0, found {}",
                manifest_path.display(),
                record.license
            ),
        );
    }
    if !is_sha256_hex(&record.sha256) {
        return asset_vault_error(
            "manifest.sha256",
            format!(
                "{}:{line} invalid sha256 '{}'",
                manifest_path.display(),
                record.sha256
            ),
        );
    }
    validate_relative_path(manifest_path, line, &record.relative_path)?;
    if !record.absolute_path.is_absolute() {
        return asset_vault_error(
            "manifest.absolute_path",
            format!(
                "{}:{line} absolute_path is not absolute",
                manifest_path.display()
            ),
        );
    }
    let expected_absolute = vault_root.join(&record.relative_path);
    if normalized_path(&expected_absolute) != normalized_path(&record.absolute_path) {
        return asset_vault_error(
            "manifest.path_consistency",
            format!(
                "{}:{line} absolute_path does not match vault root plus relative_path",
                manifest_path.display()
            ),
        );
    }
    let metadata = fs::metadata(&record.absolute_path).map_err(|error| {
        EngineError::UiRenderInvalidConfig {
            field: "editor.asset_vault.file.exists".to_string(),
            reason: format!(
                "{}:{line} failed to inspect {}: {error}",
                manifest_path.display(),
                record.absolute_path.display()
            ),
        }
    })?;
    if !metadata.is_file() {
        return asset_vault_error(
            "file.kind",
            format!(
                "{}:{line} path is not a file: {}",
                manifest_path.display(),
                record.absolute_path.display()
            ),
        );
    }
    if metadata.len() != record.bytes_on_disk {
        return asset_vault_error(
            "file.bytes_on_disk",
            format!(
                "{}:{line} {} bytes_on_disk={} actual={}",
                manifest_path.display(),
                record.absolute_path.display(),
                record.bytes_on_disk,
                metadata.len()
            ),
        );
    }
    Ok(())
}

fn validate_relative_path(
    path: &Path,
    line: usize,
    relative_path: &str,
) -> Result<(), EngineError> {
    let relative = Path::new(relative_path);
    if relative.is_absolute() {
        return asset_vault_error(
            "manifest.relative_path",
            format!("{}:{line} relative_path is absolute", path.display()),
        );
    }
    if relative
        .components()
        .any(|component| matches!(component, Component::ParentDir | Component::Prefix(_)))
    {
        return asset_vault_error(
            "manifest.relative_path",
            format!("{}:{line} relative_path escapes the vault", path.display()),
        );
    }
    Ok(())
}

fn required(
    value: Option<String>,
    path: &Path,
    line: usize,
    field: &'static str,
) -> Result<String, EngineError> {
    match value.map(|value| value.trim().to_string()) {
        Some(value) if !value.is_empty() => Ok(value),
        _ => asset_vault_error(
            format!("manifest.{field}"),
            format!("{}:{line} missing {field}", path.display()),
        ),
    }
}

fn record_score(record: &AssetVaultRecord) -> i32 {
    let key = format!(
        "{} {} {} {}",
        record.source, record.asset_id, record.title, record.relative_path
    )
    .to_ascii_lowercase();
    let mut score = match record.source.as_str() {
        "kaykit" => 400,
        "quaternius" => 360,
        "kenney" => 320,
        "polyhaven" => 240,
        _ => 100,
    };
    for (needle, weight) in [
        ("fbx", 80),
        ("glb", 75),
        ("gltf", 75),
        ("dungeon", 70),
        ("medieval", 65),
        ("castle", 60),
        ("ruin", 55),
        ("building", 45),
        ("character", 45),
        ("tree", 35),
        ("rock", 30),
        ("texture", 20),
    ] {
        if key.contains(needle) {
            score += weight;
        }
    }
    score
}

fn summary_line(counts: &BTreeMap<String, usize>) -> String {
    counts
        .iter()
        .map(|(source, count)| format!("{source}={count}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn is_verified_download_status(status: Option<&str>) -> bool {
    status
        .map(|status| VERIFIED_DOWNLOAD_STATUSES.contains(&status))
        .unwrap_or(false)
}

fn normalized_path(path: &Path) -> String {
    let mut path = path
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    if let Some(stripped) = path.strip_prefix("//?/") {
        path = stripped.to_string();
    }
    path
}

fn asset_vault_error<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(EngineError::UiRenderInvalidConfig {
        field: format!("editor.asset_vault.{}", field.into()),
        reason: reason.into(),
    })
}

#[cfg(test)]
#[path = "asset_vault_tests.rs"]
mod tests;
