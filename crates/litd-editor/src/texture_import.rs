use std::{fs, path::Path};

use basis_universal::{
    BasisTextureFormat, ColorSpace, Compressor, CompressorParams, TranscodeParameters, Transcoder,
    TranscoderTextureFormat,
};
use image::ImageFormat;
use ktx2::{Header, Index, LevelIndex};
use litd_engine::EngineError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::asset_vault::AssetVaultRecord;

const ATLAS_EDGE_PADDING: u32 = 1;
const DEFAULT_ATLAS_TILE_SIZE: u32 = 512;
const DEFAULT_ATLAS_COLUMNS: u32 = 8;
const DEFAULT_MAX_ATLAS_SIZE: u32 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextureRole {
    BaseColor,
    Normal,
    MetallicRoughness,
    UiSprite,
}

impl TextureRole {
    pub fn color_space(self) -> TextureColorSpace {
        match self {
            Self::BaseColor | Self::UiSprite => TextureColorSpace::Srgb,
            Self::Normal | Self::MetallicRoughness => TextureColorSpace::Linear,
        }
    }

    fn basis_format(self) -> BasisTextureFormat {
        match self {
            Self::BaseColor | Self::UiSprite => BasisTextureFormat::ETC1S,
            Self::Normal | Self::MetallicRoughness => BasisTextureFormat::UASTC4x4,
        }
    }

    fn basis_format_label(self) -> &'static str {
        match self.basis_format() {
            BasisTextureFormat::ETC1S => "ETC1S/BasisLZ",
            BasisTextureFormat::UASTC4x4 => "UASTC4x4",
        }
    }

    fn basis_quality(self) -> u32 {
        match self {
            Self::BaseColor | Self::UiSprite => 192,
            Self::Normal | Self::MetallicRoughness => basis_universal::UASTC_QUALITY_DEFAULT,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextureColorSpace {
    Srgb,
    Linear,
}

impl TextureColorSpace {
    fn basis_color_space(self) -> ColorSpace {
        match self {
            Self::Srgb => ColorSpace::Srgb,
            Self::Linear => ColorSpace::Linear,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureAtlasSettings {
    pub tile_size: u32,
    pub columns: u32,
    pub max_size: u32,
}

impl Default for TextureAtlasSettings {
    fn default() -> Self {
        Self {
            tile_size: DEFAULT_ATLAS_TILE_SIZE,
            columns: DEFAULT_ATLAS_COLUMNS,
            max_size: DEFAULT_MAX_ATLAS_SIZE,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextureImportReceipt {
    pub source_relative_path: String,
    pub source_absolute_path: String,
    pub source_sha256: String,
    pub source_bytes: u64,
    pub source_format: String,
    pub role: TextureRole,
    pub color_space: TextureColorSpace,
    pub width: u32,
    pub height: u32,
    pub decoded_rgba8_bytes: usize,
    pub decoded_rgba8_sha256: String,
    pub alpha_present: bool,
    pub basis_container_format: String,
    pub basis_bytes: usize,
    pub basis_sha256: String,
    pub basis_bits_per_texel: f64,
    pub gpu_transcode_format: String,
    pub gpu_transcode_bytes: usize,
    pub gpu_transcode_sha256: String,
    pub mipmaps_generated: bool,
}

#[derive(Debug, Clone)]
pub struct ProcessedTextureAsset {
    pub receipt: TextureImportReceipt,
    pub decoded_rgba8: Vec<u8>,
    pub basis_bytes: Vec<u8>,
    pub gpu_transcode_bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ktx2TextureReceipt {
    pub source_relative_path: String,
    pub source_absolute_path: String,
    pub source_sha256: String,
    pub source_bytes: u64,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub layer_count: u32,
    pub face_count: u32,
    pub level_count: u32,
    pub vk_format: String,
    pub supercompression_scheme: String,
    pub color_model: String,
    pub transfer_function: String,
    pub color_primaries: String,
    pub level_count_read: usize,
    pub level_bytes: u64,
    pub requires_basis_transcode: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ktx2Rgba8EncodeReceipt {
    pub source_relative_path: String,
    pub width: u32,
    pub height: u32,
    pub source_rgba8_bytes: usize,
    pub source_rgba8_sha256: String,
    pub ktx2_bytes: usize,
    pub ktx2_sha256: String,
    pub vk_format: String,
    pub type_size: u32,
    pub dfd_byte_offset: u32,
    pub dfd_byte_length: u32,
    pub kvd_byte_offset: u32,
    pub kvd_byte_length: u32,
    pub level_byte_offset: u64,
    pub level_byte_length: u64,
    pub writer: String,
}

#[derive(Debug, Clone)]
pub struct Ktx2Rgba8Texture {
    pub receipt: Ktx2Rgba8EncodeReceipt,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextureAtlasPlacement {
    pub source_relative_path: String,
    pub role: TextureRole,
    pub source_sha256: String,
    pub decoded_rgba8_sha256: String,
    pub tile_index: usize,
    pub tile_x: u32,
    pub tile_y: u32,
    pub uv_min: [f32; 2],
    pub uv_max: [f32; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextureAtlasReceipt {
    pub atlas_id: String,
    pub width: u32,
    pub height: u32,
    pub tile_size: u32,
    pub columns: u32,
    pub rows: u32,
    pub texture_count: usize,
    pub rgba8_bytes: usize,
    pub rgba8_sha256: String,
    pub placements: Vec<TextureAtlasPlacement>,
}

#[derive(Debug, Clone)]
pub struct TextureAtlasBuild {
    pub receipt: TextureAtlasReceipt,
    pub rgba8: Vec<u8>,
}

pub fn import_texture_asset(
    record: &AssetVaultRecord,
    role: TextureRole,
) -> Result<ProcessedTextureAsset, EngineError> {
    let bytes = verified_record_bytes(record, "editor.texture_import.source")?;
    let source_format = texture_source_format(&record.relative_path)?;
    if source_format == "ktx2" {
        return texture_import_error(
            "ktx2.transcode",
            format!(
                "{} is a KTX2 container; validate it with validate_ktx2_texture_record and transcode before atlas import",
                record.relative_path
            ),
        );
    }
    if source_format == "basis" {
        return texture_import_error(
            "basis.transcode",
            format!(
                "{} is already Basis Universal; runtime transcode import is not wired for atlas source pixels",
                record.relative_path
            ),
        );
    }

    let decoded_format =
        image::guess_format(&bytes).map_err(|error| EngineError::UiRenderInvalidConfig {
            field: "editor.texture_import.image.format".to_string(),
            reason: format!(
                "{} failed image format detection: {error}",
                record.relative_path
            ),
        })?;
    validate_extension_matches_image_format(&source_format, decoded_format, record)?;
    let image = image::load_from_memory_with_format(&bytes, decoded_format).map_err(|error| {
        EngineError::UiRenderInvalidConfig {
            field: "editor.texture_import.image.decode".to_string(),
            reason: format!("{} failed image decode: {error}", record.relative_path),
        }
    })?;
    let rgba = image.to_rgba8();
    let width = rgba.width();
    let height = rgba.height();
    validate_texture_dimensions(width, height, &record.relative_path)?;
    let decoded_rgba8 = rgba.into_raw();
    validate_rgba_len(width, height, &decoded_rgba8, &record.relative_path)?;
    let decoded_rgba8_sha256 = sha256_hex(&decoded_rgba8);
    let alpha_present = decoded_rgba8
        .chunks_exact(4)
        .any(|pixel| pixel[3] != u8::MAX);

    let (basis_bytes, basis_bits_per_texel) =
        encode_basis_universal(&decoded_rgba8, width, height, role, &record.relative_path)?;
    let basis_sha256 = sha256_hex(&basis_bytes);
    let (gpu_transcode_format, gpu_transcode_bytes) =
        transcode_basis_to_gpu_blocks(&basis_bytes, width, height, &record.relative_path)?;
    let gpu_transcode_sha256 = sha256_hex(&gpu_transcode_bytes);

    let receipt = TextureImportReceipt {
        source_relative_path: record.relative_path.clone(),
        source_absolute_path: record.absolute_path.display().to_string(),
        source_sha256: record.sha256.clone(),
        source_bytes: record.bytes_on_disk,
        source_format,
        role,
        color_space: role.color_space(),
        width,
        height,
        decoded_rgba8_bytes: decoded_rgba8.len(),
        decoded_rgba8_sha256,
        alpha_present,
        basis_container_format: role.basis_format_label().to_string(),
        basis_bytes: basis_bytes.len(),
        basis_sha256,
        basis_bits_per_texel,
        gpu_transcode_format,
        gpu_transcode_bytes: gpu_transcode_bytes.len(),
        gpu_transcode_sha256,
        mipmaps_generated: true,
    };
    Ok(ProcessedTextureAsset {
        receipt,
        decoded_rgba8,
        basis_bytes,
        gpu_transcode_bytes,
    })
}

pub fn validate_ktx2_texture_record(
    record: &AssetVaultRecord,
) -> Result<Ktx2TextureReceipt, EngineError> {
    let bytes = verified_record_bytes(record, "editor.texture_import.ktx2.source")?;
    let source_format = texture_source_format(&record.relative_path)?;
    if source_format != "ktx2" {
        return texture_import_error(
            "ktx2.extension",
            format!("{} is not a .ktx2 texture source", record.relative_path),
        );
    }
    let reader = ktx2::Reader::new(bytes.as_slice()).map_err(|error| {
        EngineError::UiRenderInvalidConfig {
            field: "editor.texture_import.ktx2.parse".to_string(),
            reason: format!("{} failed KTX2 validation: {error:?}", record.relative_path),
        }
    })?;
    let header = reader.header();
    if header.pixel_height == 0 {
        return texture_import_error(
            "ktx2.dimension",
            format!("{} is not a 2D texture", record.relative_path),
        );
    }
    let levels = reader.levels().collect::<Vec<_>>();
    let level_bytes = levels.iter().map(|level| level.data.len() as u64).sum();
    let requires_basis_transcode = header.format.is_none()
        || header
            .supercompression_scheme
            .map(|scheme| format!("{scheme:?}"))
            .unwrap_or_else(|| "None".to_string())
            .contains("Basis");
    Ok(Ktx2TextureReceipt {
        source_relative_path: record.relative_path.clone(),
        source_absolute_path: record.absolute_path.display().to_string(),
        source_sha256: record.sha256.clone(),
        source_bytes: record.bytes_on_disk,
        width: header.pixel_width,
        height: header.pixel_height,
        depth: header.pixel_depth,
        layer_count: header.layer_count.max(1),
        face_count: header.face_count,
        level_count: header.level_count.max(1),
        vk_format: header
            .format
            .map(|format| format!("{format:?}"))
            .unwrap_or_else(|| "VK_FORMAT_UNDEFINED".to_string()),
        supercompression_scheme: header
            .supercompression_scheme
            .map(|scheme| format!("{scheme:?}"))
            .unwrap_or_else(|| "None".to_string()),
        color_model: reader
            .color_model()
            .map(|value| format!("{value:?}"))
            .unwrap_or_else(|| "unknown".to_string()),
        transfer_function: reader
            .transfer_function()
            .map(|value| format!("{value:?}"))
            .unwrap_or_else(|| "unknown".to_string()),
        color_primaries: reader
            .color_primaries()
            .map(|value| format!("{value:?}"))
            .unwrap_or_else(|| "unknown".to_string()),
        level_count_read: levels.len(),
        level_bytes,
        requires_basis_transcode,
    })
}

pub fn encode_rgba8_ktx2(
    source_relative_path: impl Into<String>,
    rgba8: &[u8],
    width: u32,
    height: u32,
    writer: &str,
) -> Result<Ktx2Rgba8Texture, EngineError> {
    let source_relative_path = source_relative_path.into();
    validate_texture_dimensions(width, height, &source_relative_path)?;
    validate_rgba_len(width, height, rgba8, &source_relative_path)?;
    let writer = writer.trim();
    if writer.is_empty() {
        return texture_import_error("ktx2.writer", "KTX2 writer metadata is required");
    }

    let (basic_dfd, type_size) = ktx2::dfd::Basic::from_format(ktx2::Format::R8G8B8A8_SRGB)
        .map_err(|error| EngineError::UiRenderInvalidConfig {
            field: "editor.texture_import.ktx2.dfd".to_string(),
            reason: format!("failed to build KTX2 DFD: {error:?}"),
        })?;
    let dfd_block = ktx2::dfd::Block::Basic(basic_dfd);
    let dfd_payload_length = dfd_block.serialized_length();
    let dfd_byte_length = 4_usize.checked_add(dfd_payload_length).ok_or_else(|| {
        EngineError::UiRenderInvalidConfig {
            field: "editor.texture_import.ktx2.layout".to_string(),
            reason: "KTX2 DFD length overflowed".to_string(),
        }
    })?;
    let kvd = build_ktx2_key_value_data(&[
        ("KTXwriter", writer),
        ("KTXorientation", "S=r,T=d"),
        ("LITDsource", &source_relative_path),
    ])?;

    let dfd_byte_offset = Header::LENGTH + LevelIndex::LENGTH;
    let kvd_byte_offset = align_ktx2_offset(dfd_byte_offset + dfd_byte_length)?;
    let level_byte_offset = align_ktx2_offset(kvd_byte_offset + kvd.len())?;
    let header = Header {
        format: Some(ktx2::Format::R8G8B8A8_SRGB),
        type_size,
        pixel_width: width,
        pixel_height: height,
        pixel_depth: 0,
        layer_count: 0,
        face_count: 1,
        level_count: 1,
        supercompression_scheme: None,
        index: Index {
            dfd_byte_offset: checked_u32(dfd_byte_offset, "ktx2.dfd_offset")?,
            dfd_byte_length: checked_u32(dfd_byte_length, "ktx2.dfd_length")?,
            kvd_byte_offset: checked_u32(kvd_byte_offset, "ktx2.kvd_offset")?,
            kvd_byte_length: checked_u32(kvd.len(), "ktx2.kvd_length")?,
            sgd_byte_offset: 0,
            sgd_byte_length: 0,
        },
    };
    let level_index = LevelIndex {
        byte_offset: checked_u64(level_byte_offset, "ktx2.level_offset")?,
        byte_length: rgba8.len() as u64,
        uncompressed_byte_length: rgba8.len() as u64,
    };

    let mut bytes = Vec::with_capacity(level_byte_offset + rgba8.len());
    bytes.extend_from_slice(&header.as_bytes());
    bytes.extend_from_slice(&level_index.as_bytes());
    pad_vec_to_offset(&mut bytes, dfd_byte_offset);
    bytes.extend_from_slice(&(dfd_byte_length as u32).to_le_bytes());
    let dfd_start = bytes.len();
    bytes.resize(dfd_start + dfd_payload_length, 0);
    dfd_block.to_bytes(&mut bytes[dfd_start..dfd_start + dfd_payload_length]);
    pad_vec_to_offset(&mut bytes, kvd_byte_offset);
    bytes.extend_from_slice(&kvd);
    pad_vec_to_offset(&mut bytes, level_byte_offset);
    bytes.extend_from_slice(rgba8);

    let reader = ktx2::Reader::new(bytes.as_slice()).map_err(|error| {
        EngineError::UiRenderInvalidConfig {
            field: "editor.texture_import.ktx2.generated_parse".to_string(),
            reason: format!(
                "generated KTX2 for {} failed validation: {error:?}",
                source_relative_path
            ),
        }
    })?;
    let header_readback = reader.header();
    let levels = reader.levels().collect::<Vec<_>>();
    if header_readback.pixel_width != width
        || header_readback.pixel_height != height
        || header_readback.format != Some(ktx2::Format::R8G8B8A8_SRGB)
        || levels.len() != 1
        || levels[0].data.len() != rgba8.len()
        || levels[0].data != rgba8
    {
        return texture_import_error(
            "ktx2.generated_readback",
            format!(
                "generated KTX2 readback mismatch for {}: header={header_readback:?} levels={}",
                source_relative_path,
                levels.len()
            ),
        );
    }

    let ktx2_sha256 = sha256_hex(&bytes);
    Ok(Ktx2Rgba8Texture {
        receipt: Ktx2Rgba8EncodeReceipt {
            source_relative_path,
            width,
            height,
            source_rgba8_bytes: rgba8.len(),
            source_rgba8_sha256: sha256_hex(rgba8),
            ktx2_bytes: bytes.len(),
            ktx2_sha256,
            vk_format: "R8G8B8A8_SRGB".to_string(),
            type_size,
            dfd_byte_offset: header.index.dfd_byte_offset,
            dfd_byte_length: header.index.dfd_byte_length,
            kvd_byte_offset: header.index.kvd_byte_offset,
            kvd_byte_length: header.index.kvd_byte_length,
            level_byte_offset: level_index.byte_offset,
            level_byte_length: level_index.byte_length,
            writer: writer.to_string(),
        },
        bytes,
    })
}

pub fn build_texture_atlas(
    textures: &[ProcessedTextureAsset],
    settings: TextureAtlasSettings,
) -> Result<TextureAtlasBuild, EngineError> {
    validate_atlas_settings(settings)?;
    if textures.is_empty() {
        return texture_import_error("atlas.inputs", "at least one texture is required");
    }
    let rows = (textures.len() as u32).div_ceil(settings.columns);
    let width = settings
        .columns
        .checked_mul(settings.tile_size)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.texture_import.atlas.size".to_string(),
            reason: "atlas width overflow".to_string(),
        })?;
    let height =
        rows.checked_mul(settings.tile_size)
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.texture_import.atlas.size".to_string(),
                reason: "atlas height overflow".to_string(),
            })?;
    if width > settings.max_size || height > settings.max_size {
        return texture_import_error(
            "atlas.capacity",
            format!(
                "atlas {width}x{height} exceeds max {}x{}",
                settings.max_size, settings.max_size
            ),
        );
    }
    let mut rgba8 = vec![0_u8; rgba_len(width, height, "generated://texture-atlas")?];
    let mut placements = Vec::with_capacity(textures.len());
    for (index, texture) in textures.iter().enumerate() {
        let tile_x = (index as u32 % settings.columns) * settings.tile_size;
        let tile_y = (index as u32 / settings.columns) * settings.tile_size;
        copy_resampled_tile(
            &mut rgba8,
            width,
            height,
            tile_x,
            tile_y,
            settings.tile_size,
            texture,
        )?;
        let min_u = (tile_x + ATLAS_EDGE_PADDING) as f32 / width as f32;
        let min_v = (tile_y + ATLAS_EDGE_PADDING) as f32 / height as f32;
        let max_u = (tile_x + settings.tile_size - ATLAS_EDGE_PADDING) as f32 / width as f32;
        let max_v = (tile_y + settings.tile_size - ATLAS_EDGE_PADDING) as f32 / height as f32;
        placements.push(TextureAtlasPlacement {
            source_relative_path: texture.receipt.source_relative_path.clone(),
            role: texture.receipt.role,
            source_sha256: texture.receipt.source_sha256.clone(),
            decoded_rgba8_sha256: texture.receipt.decoded_rgba8_sha256.clone(),
            tile_index: index,
            tile_x,
            tile_y,
            uv_min: [min_u, min_v],
            uv_max: [max_u, max_v],
        });
    }
    let rgba8_sha256 = sha256_hex(&rgba8);
    let atlas_id = format!("litd.texture_atlas.rgba8.{}", &rgba8_sha256[..16]);
    Ok(TextureAtlasBuild {
        receipt: TextureAtlasReceipt {
            atlas_id,
            width,
            height,
            tile_size: settings.tile_size,
            columns: settings.columns,
            rows,
            texture_count: textures.len(),
            rgba8_bytes: rgba8.len(),
            rgba8_sha256,
            placements,
        },
        rgba8,
    })
}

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

fn verified_record_bytes(record: &AssetVaultRecord, field: &str) -> Result<Vec<u8>, EngineError> {
    if record.bytes_on_disk == 0 {
        return texture_import_error("source.bytes", "texture source must be non-empty");
    }
    let bytes =
        fs::read(&record.absolute_path).map_err(|error| EngineError::UiRenderInvalidConfig {
            field: format!("{field}.read"),
            reason: format!("failed to read {}: {error}", record.absolute_path.display()),
        })?;
    if bytes.len() as u64 != record.bytes_on_disk {
        return texture_import_error(
            "source.bytes",
            format!(
                "{} manifest_bytes={} actual_bytes={}",
                record.relative_path,
                record.bytes_on_disk,
                bytes.len()
            ),
        );
    }
    let actual_sha256 = sha256_hex(&bytes);
    if actual_sha256 != record.sha256 {
        return texture_import_error(
            "source.sha256",
            format!(
                "{} manifest_sha256={} actual_sha256={actual_sha256}",
                record.relative_path, record.sha256
            ),
        );
    }
    Ok(bytes)
}

fn texture_source_format(relative_path: &str) -> Result<String, EngineError> {
    match Path::new(relative_path)
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => Ok("png".to_string()),
        Some("jpg" | "jpeg") => Ok("jpeg".to_string()),
        Some("ktx2") => Ok("ktx2".to_string()),
        Some("basis") => Ok("basis".to_string()),
        _ => texture_import_error(
            "source.extension",
            format!("{relative_path} is not a supported texture source extension"),
        ),
    }
}

fn validate_extension_matches_image_format(
    source_format: &str,
    decoded_format: ImageFormat,
    record: &AssetVaultRecord,
) -> Result<(), EngineError> {
    let expected = match source_format {
        "png" => ImageFormat::Png,
        "jpeg" => ImageFormat::Jpeg,
        _ => {
            return texture_import_error(
                "image.format",
                format!(
                    "{} cannot be decoded as a raster image",
                    record.relative_path
                ),
            );
        }
    };
    if decoded_format != expected {
        return texture_import_error(
            "image.format",
            format!(
                "{} extension says {source_format}, but bytes decode as {decoded_format:?}",
                record.relative_path
            ),
        );
    }
    Ok(())
}

fn validate_texture_dimensions(width: u32, height: u32, source: &str) -> Result<(), EngineError> {
    if width == 0 || height == 0 {
        return texture_import_error("image.dimensions", format!("{source} has zero dimensions"));
    }
    if width > basis_universal::IMAGE_DIMENSION_MAX || height > basis_universal::IMAGE_DIMENSION_MAX
    {
        return texture_import_error(
            "image.dimensions",
            format!(
                "{source} dimensions {width}x{height} exceed Basis Universal maximum {}",
                basis_universal::IMAGE_DIMENSION_MAX
            ),
        );
    }
    Ok(())
}

fn validate_rgba_len(
    width: u32,
    height: u32,
    rgba8: &[u8],
    source: &str,
) -> Result<(), EngineError> {
    let expected = rgba_len(width, height, source)?;
    if rgba8.len() != expected {
        return texture_import_error(
            "image.rgba8",
            format!(
                "{source} decoded RGBA byte count {} != expected {expected}",
                rgba8.len()
            ),
        );
    }
    Ok(())
}

fn encode_basis_universal(
    rgba8: &[u8],
    width: u32,
    height: u32,
    role: TextureRole,
    source: &str,
) -> Result<(Vec<u8>, f64), EngineError> {
    let mut params = CompressorParams::new();
    params.set_basis_format(role.basis_format());
    params.set_color_space(role.color_space().basis_color_space());
    params.set_mip_color_space(role.color_space().basis_color_space());
    params.set_generate_mipmaps(true);
    match role.basis_format() {
        BasisTextureFormat::ETC1S => params.set_etc1s_quality_level(role.basis_quality()),
        BasisTextureFormat::UASTC4x4 => {
            params.set_uastc_quality_level(role.basis_quality());
            params.set_rdo_uastc(None);
        }
    }
    if role == TextureRole::Normal {
        params.tune_for_normal_maps();
    }
    {
        let mut image = params.source_image_mut(0);
        image.init(rgba8, width, height, 4);
    }
    let mut compressor = Compressor::new(1);
    let initialized = unsafe { compressor.init(&params) };
    if !initialized {
        return texture_import_error(
            "basis.init",
            format!("{source} failed Basis Universal compressor initialization"),
        );
    }
    unsafe {
        compressor
            .process()
            .map_err(|error| EngineError::UiRenderInvalidConfig {
                field: "editor.texture_import.basis.process".to_string(),
                reason: format!("{source} failed Basis Universal compression: {error:?}"),
            })?;
    }
    let basis = compressor.basis_file().to_vec();
    if basis.is_empty() {
        return texture_import_error(
            "basis.bytes",
            format!("{source} produced an empty Basis Universal payload"),
        );
    }
    Ok((basis, compressor.bits_per_texel()))
}

fn transcode_basis_to_gpu_blocks(
    basis: &[u8],
    width: u32,
    height: u32,
    source: &str,
) -> Result<(String, Vec<u8>), EngineError> {
    let mut transcoder = Transcoder::new();
    if !transcoder.validate_header(basis) {
        return texture_import_error(
            "basis.header",
            format!("{source} Basis payload failed header validation"),
        );
    }
    transcoder
        .prepare_transcoding(basis)
        .map_err(|_| EngineError::UiRenderInvalidConfig {
            field: "editor.texture_import.basis.prepare_transcoding".to_string(),
            reason: format!("{source} failed Basis transcode preparation"),
        })?;
    let format = TranscoderTextureFormat::BC7_RGBA;
    let output = transcoder
        .transcode_image_level(
            basis,
            format,
            TranscodeParameters {
                image_index: 0,
                level_index: 0,
                decode_flags: None,
                output_row_pitch_in_blocks_or_pixels: None,
                output_rows_in_pixels: None,
            },
        )
        .map_err(|error| EngineError::UiRenderInvalidConfig {
            field: "editor.texture_import.basis.transcode".to_string(),
            reason: format!("{source} failed Basis -> BC7 transcode: {error:?}"),
        })?;
    transcoder.end_transcoding();
    let expected = expected_bc7_bytes(width, height)?;
    if output.len() != expected {
        return texture_import_error(
            "basis.transcode.bytes",
            format!(
                "{source} BC7 byte count {} != expected {expected}",
                output.len()
            ),
        );
    }
    Ok((format.format_name().to_string(), output))
}

fn validate_atlas_settings(settings: TextureAtlasSettings) -> Result<(), EngineError> {
    if settings.tile_size <= ATLAS_EDGE_PADDING * 2 {
        return texture_import_error("atlas.tile_size", "tile_size must leave room for padding");
    }
    if settings.columns == 0 || settings.max_size == 0 {
        return texture_import_error("atlas.settings", "columns and max_size must be non-zero");
    }
    if settings.tile_size > settings.max_size {
        return texture_import_error("atlas.tile_size", "tile_size exceeds max atlas size");
    }
    Ok(())
}

fn copy_resampled_tile(
    target: &mut [u8],
    atlas_width: u32,
    atlas_height: u32,
    tile_x: u32,
    tile_y: u32,
    tile_size: u32,
    texture: &ProcessedTextureAsset,
) -> Result<(), EngineError> {
    let source = &texture.receipt.source_relative_path;
    validate_rgba_len(
        texture.receipt.width,
        texture.receipt.height,
        &texture.decoded_rgba8,
        source,
    )?;
    for y in 0..tile_size {
        for x in 0..tile_size {
            let inner_x = x.clamp(ATLAS_EDGE_PADDING, tile_size - ATLAS_EDGE_PADDING - 1)
                - ATLAS_EDGE_PADDING;
            let inner_y = y.clamp(ATLAS_EDGE_PADDING, tile_size - ATLAS_EDGE_PADDING - 1)
                - ATLAS_EDGE_PADDING;
            let inner_span = tile_size - ATLAS_EDGE_PADDING * 2;
            let src_x = inner_x * texture.receipt.width / inner_span;
            let src_y = inner_y * texture.receipt.height / inner_span;
            let pixel = read_rgba_pixel(
                &texture.decoded_rgba8,
                texture.receipt.width,
                texture.receipt.height,
                src_x.min(texture.receipt.width - 1),
                src_y.min(texture.receipt.height - 1),
                source,
            )?;
            write_rgba_pixel(
                target,
                atlas_width,
                atlas_height,
                tile_x + x,
                tile_y + y,
                pixel,
                source,
            )?;
        }
    }
    Ok(())
}

fn read_rgba_pixel(
    rgba8: &[u8],
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    source: &str,
) -> Result<[u8; 4], EngineError> {
    if x >= width || y >= height {
        return texture_import_error(
            "atlas.sample",
            format!("{source} sample coordinate {x},{y} exceeds {width}x{height}"),
        );
    }
    let offset = ((y as usize * width as usize) + x as usize) * 4;
    Ok([
        rgba8[offset],
        rgba8[offset + 1],
        rgba8[offset + 2],
        rgba8[offset + 3],
    ])
}

fn write_rgba_pixel(
    target: &mut [u8],
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    pixel: [u8; 4],
    source: &str,
) -> Result<(), EngineError> {
    if x >= width || y >= height {
        return texture_import_error(
            "atlas.write",
            format!("{source} atlas coordinate {x},{y} exceeds {width}x{height}"),
        );
    }
    let offset = ((y as usize * width as usize) + x as usize) * 4;
    target[offset..offset + 4].copy_from_slice(&pixel);
    Ok(())
}

fn expected_bc7_bytes(width: u32, height: u32) -> Result<usize, EngineError> {
    let blocks_x = width.div_ceil(4);
    let blocks_y = height.div_ceil(4);
    blocks_x
        .checked_mul(blocks_y)
        .and_then(|blocks| blocks.checked_mul(16))
        .map(|bytes| bytes as usize)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.texture_import.basis.transcode.bytes".to_string(),
            reason: "BC7 byte count overflow".to_string(),
        })
}

fn rgba_len(width: u32, height: u32, source: &str) -> Result<usize, EngineError> {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.texture_import.image.rgba8".to_string(),
            reason: format!("{source} dimensions overflow RGBA byte count"),
        })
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

fn build_ktx2_key_value_data(pairs: &[(&str, &str)]) -> Result<Vec<u8>, EngineError> {
    let mut data = Vec::new();
    for (key, value) in pairs {
        if key.is_empty() || key.as_bytes().contains(&0) {
            return texture_import_error(
                "ktx2.kvd.key",
                format!("invalid KTX2 key/value key '{key}'"),
            );
        }
        let mut payload = Vec::with_capacity(key.len() + 1 + value.len());
        payload.extend_from_slice(key.as_bytes());
        payload.push(0);
        payload.extend_from_slice(value.as_bytes());
        let payload_len = checked_u32(payload.len(), "ktx2.kvd.entry_length")?;
        data.extend_from_slice(&payload_len.to_le_bytes());
        data.extend_from_slice(&payload);
        let aligned = align_ktx2_offset(data.len())?;
        pad_vec_to_offset(&mut data, aligned);
    }
    Ok(data)
}

fn align_ktx2_offset(value: usize) -> Result<usize, EngineError> {
    value
        .checked_add(3)
        .map(|value| value & !3)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.texture_import.ktx2.layout".to_string(),
            reason: "KTX2 4-byte alignment overflowed".to_string(),
        })
}

fn pad_vec_to_offset(bytes: &mut Vec<u8>, offset: usize) {
    if bytes.len() < offset {
        bytes.resize(offset, 0);
    }
}

fn checked_u32(value: usize, field: &str) -> Result<u32, EngineError> {
    u32::try_from(value).map_err(|_| EngineError::UiRenderInvalidConfig {
        field: format!("editor.texture_import.{field}"),
        reason: format!("value {value} does not fit in u32"),
    })
}

fn checked_u64(value: usize, field: &str) -> Result<u64, EngineError> {
    u64::try_from(value).map_err(|_| EngineError::UiRenderInvalidConfig {
        field: format!("editor.texture_import.{field}"),
        reason: format!("value {value} does not fit in u64"),
    })
}

fn sha256_file(path: &Path) -> Result<String, EngineError> {
    let bytes = fs::read(path).map_err(|error| EngineError::UiRenderInvalidConfig {
        field: "editor.texture_import.artifacts.readback".to_string(),
        reason: format!("failed to read {}: {error}", path.display()),
    })?;
    Ok(sha256_hex(&bytes))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn texture_import_error<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(EngineError::UiRenderInvalidConfig {
        field: format!("editor.texture_import.{}", field.into()),
        reason: reason.into(),
    })
}

#[cfg(test)]
#[path = "texture_import_tests.rs"]
mod tests;
