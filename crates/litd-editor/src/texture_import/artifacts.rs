use std::{fs, path::Path};

use litd_engine::EngineError;
use serde::{Deserialize, Serialize};

use super::ProcessedTextureAsset;
use super::{TextureAtlasBuild, TextureAtlasReceipt, TextureImportReceipt, sha256_hex};

pub fn write_texture_import_artifacts(
    root: impl AsRef<Path>,
    textures: &[ProcessedTextureAsset],
    atlas: &TextureAtlasBuild,
) -> Result<TextureImportArtifactReceipt, EngineError> {
    let root = root.as_ref();
    fs::create_dir_all(root).map_err(|error| EngineError::UiRenderInvalidConfig {
        field: "editor.texture_import.artifacts.create_dir".to_string(),
        reason: format!("failed to create {}: {error}", root.display()),
    })?;
    let mut texture_files = Vec::with_capacity(textures.len() * 2);
    for texture in textures {
        let stem = artifact_stem(&texture.receipt.source_relative_path);
        let basis_path = root.join(format!("{stem}.basis"));
        let gpu_path = root.join(format!("{stem}.bc7"));
        write_bytes(&basis_path, &texture.basis_bytes, "basis")?;
        write_bytes(&gpu_path, &texture.gpu_transcode_bytes, "bc7")?;
        texture_files.push(TextureArtifactFile {
            source_relative_path: texture.receipt.source_relative_path.clone(),
            kind: "basis".to_string(),
            path: basis_path.display().to_string(),
            bytes: texture.basis_bytes.len(),
            sha256: sha256_file(&basis_path)?,
        });
        texture_files.push(TextureArtifactFile {
            source_relative_path: texture.receipt.source_relative_path.clone(),
            kind: "bc7".to_string(),
            path: gpu_path.display().to_string(),
            bytes: texture.gpu_transcode_bytes.len(),
            sha256: sha256_file(&gpu_path)?,
        });
    }
    let atlas_path = root.join("texture_atlas.rgba8");
    write_bytes(&atlas_path, &atlas.rgba8, "atlas")?;
    let manifest_path = root.join("texture_import_manifest.json");
    let manifest = TextureImportManifest {
        textures: textures
            .iter()
            .map(|texture| texture.receipt.clone())
            .collect(),
        atlas: atlas.receipt.clone(),
        texture_files: texture_files.clone(),
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|error| {
        EngineError::UiRenderInvalidConfig {
            field: "editor.texture_import.artifacts.manifest".to_string(),
            reason: format!("failed to serialize texture import manifest: {error}"),
        }
    })?;
    write_bytes(&manifest_path, &manifest_bytes, "manifest")?;
    Ok(TextureImportArtifactReceipt {
        manifest_path: manifest_path.display().to_string(),
        manifest_bytes: manifest_bytes.len(),
        manifest_sha256: sha256_file(&manifest_path)?,
        atlas_path: atlas_path.display().to_string(),
        atlas_bytes: atlas.rgba8.len(),
        atlas_sha256: sha256_file(&atlas_path)?,
        texture_files,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextureImportManifest {
    pub textures: Vec<TextureImportReceipt>,
    pub atlas: TextureAtlasReceipt,
    pub texture_files: Vec<TextureArtifactFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextureArtifactFile {
    pub source_relative_path: String,
    pub kind: String,
    pub path: String,
    pub bytes: usize,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextureImportArtifactReceipt {
    pub manifest_path: String,
    pub manifest_bytes: usize,
    pub manifest_sha256: String,
    pub atlas_path: String,
    pub atlas_bytes: usize,
    pub atlas_sha256: String,
    pub texture_files: Vec<TextureArtifactFile>,
}

fn artifact_stem(relative_path: &str) -> String {
    relative_path
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

fn write_bytes(path: &Path, bytes: &[u8], kind: &str) -> Result<(), EngineError> {
    fs::write(path, bytes).map_err(|error| EngineError::UiRenderInvalidConfig {
        field: format!("editor.texture_import.artifacts.{kind}.write"),
        reason: format!("failed to write {}: {error}", path.display()),
    })
}

fn sha256_file(path: &Path) -> Result<String, EngineError> {
    let bytes = fs::read(path).map_err(|error| EngineError::UiRenderInvalidConfig {
        field: "editor.texture_import.artifacts.readback".to_string(),
        reason: format!("failed to read {}: {error}", path.display()),
    })?;
    Ok(sha256_hex(&bytes))
}
