use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use litd_engine::EngineError;

#[path = "asset_vault_manifest.rs"]
mod manifest;

#[cfg(test)]
use manifest::is_verified_download_status;
use manifest::{asset_vault_error, load_manifest_records};

static DEFAULT_CATALOG: OnceLock<Result<Arc<AssetVaultCatalog>, String>> = OnceLock::new();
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

#[cfg(test)]
#[path = "asset_vault_tests.rs"]
mod tests;
