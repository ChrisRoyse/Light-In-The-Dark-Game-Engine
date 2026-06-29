use litd_engine::{EngineError, render::editor_world::EditorWorldTextureData};

use crate::asset_vault::AssetVaultRecord;

use super::invalid_composition;

const TILE_SIZE: u32 = 512;
const ATLAS_COLUMNS: u32 = 8;
const ATLAS_ROWS: u32 = 8;
const ATLAS_SIZE: u32 = TILE_SIZE * ATLAS_COLUMNS;
const MAX_TILES: usize = (ATLAS_COLUMNS * ATLAS_ROWS) as usize;
const DEFAULT_BASE_COLOR_RGBA: [u8; 4] = [255, 255, 255, 255];
const DEFAULT_NORMAL_RGBA: [u8; 4] = [128, 128, 255, 255];
const DEFAULT_METALLIC_ROUGHNESS_RGBA: [u8; 4] = [255, 255, 0, 255];

#[derive(Debug, Clone, Copy)]
pub(super) struct AtlasRegion {
    tile_index: usize,
}

impl AtlasRegion {
    pub(super) fn map_uv(self, uv: [f32; 2]) -> [f32; 2] {
        let col = (self.tile_index as u32) % ATLAS_COLUMNS;
        let row = (self.tile_index as u32) / ATLAS_COLUMNS;
        let margin = 1.0_f32;
        let span = TILE_SIZE as f32 - margin * 2.0;
        let local_u = uv[0].rem_euclid(1.0);
        let local_v = uv[1].rem_euclid(1.0);
        [
            (col as f32 * TILE_SIZE as f32 + margin + local_u * span) / ATLAS_SIZE as f32,
            (row as f32 * TILE_SIZE as f32 + margin + local_v * span) / ATLAS_SIZE as f32,
        ]
    }
}

#[derive(Debug, Clone)]
struct AtlasTile {
    source_path: String,
    region: AtlasRegion,
}

pub(super) struct TextureAtlasData {
    pub(super) base_color: EditorWorldTextureData,
    pub(super) normal: EditorWorldTextureData,
    pub(super) metallic_roughness: EditorWorldTextureData,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum MetallicRoughnessSource {
    Arm,
    RoughnessOnly,
}

pub(super) struct TextureAtlasBuilder {
    base_color_rgba8: Vec<u8>,
    normal_rgba8: Vec<u8>,
    metallic_roughness_rgba8: Vec<u8>,
    tiles: Vec<AtlasTile>,
}

impl TextureAtlasBuilder {
    pub(super) fn new() -> Self {
        let mut atlas = Self {
            base_color_rgba8: filled_atlas(DEFAULT_BASE_COLOR_RGBA),
            normal_rgba8: filled_atlas(DEFAULT_NORMAL_RGBA),
            metallic_roughness_rgba8: filled_atlas(DEFAULT_METALLIC_ROUGHNESS_RGBA),
            tiles: Vec::new(),
        };
        atlas.tiles.push(AtlasTile {
            source_path: "generated://gltf-spec-default/base-color-white".to_string(),
            region: AtlasRegion { tile_index: 0 },
        });
        atlas
    }

    pub(super) fn region_for_material(
        &mut self,
        material: &gltf::Material<'_>,
        scene_source_relative_path: &str,
        images: &[gltf::image::Data],
    ) -> Result<AtlasRegion, EngineError> {
        let Some(info) = material.pbr_metallic_roughness().base_color_texture() else {
            return Ok(self.tiles[0].region);
        };
        let texture = info.texture();
        let image = texture.source();
        let source_path = image_source_relative_path(scene_source_relative_path, &image);
        if let Some(tile) = self
            .tiles
            .iter()
            .find(|tile| tile.source_path == source_path)
        {
            return Ok(tile.region);
        }
        let image_data =
            images
                .get(image.index())
                .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                    field: "editor.asset_scene.composition.atlas.image".to_string(),
                    reason: format!(
                        "{} references missing imported image {}",
                        source_path,
                        image.index()
                    ),
                })?;
        self.push_tile(source_path, image_data)
    }

    pub(super) fn region_for_manifest_pbr(
        &mut self,
        base_color: &AssetVaultRecord,
        normal: &AssetVaultRecord,
        metallic_roughness: &AssetVaultRecord,
        metallic_roughness_source: MetallicRoughnessSource,
    ) -> Result<AtlasRegion, EngineError> {
        if let Some(tile) = self
            .tiles
            .iter()
            .find(|tile| tile.source_path == base_color.relative_path)
        {
            return Ok(tile.region);
        }
        if self.tiles.len() >= MAX_TILES {
            return invalid_composition(
                "atlas.capacity",
                format!("PBR atlas exceeds {MAX_TILES} texture tiles"),
            );
        }
        let base_color_image = decode_manifest_rgba(base_color)?;
        let normal_image = decode_manifest_rgba(normal)?;
        let metallic_roughness_image = decode_manifest_rgba(metallic_roughness)?;
        let region = AtlasRegion {
            tile_index: self.tiles.len(),
        };
        copy_rgba_to_tile(
            &mut self.base_color_rgba8,
            region,
            base_color_image.width(),
            base_color_image.height(),
            base_color_image.as_raw(),
            &base_color.relative_path,
        )?;
        copy_rgba_to_tile(
            &mut self.normal_rgba8,
            region,
            normal_image.width(),
            normal_image.height(),
            normal_image.as_raw(),
            &normal.relative_path,
        )?;
        copy_metallic_roughness_to_tile(
            &mut self.metallic_roughness_rgba8,
            region,
            metallic_roughness_image.width(),
            metallic_roughness_image.height(),
            metallic_roughness_image.as_raw(),
            &metallic_roughness.relative_path,
            metallic_roughness_source,
        )?;
        self.tiles.push(AtlasTile {
            source_path: base_color.relative_path.clone(),
            region,
        });
        Ok(region)
    }

    pub(super) fn into_texture_data(self) -> Result<TextureAtlasData, EngineError> {
        let tile_count = self.tiles.len();
        let base_color = EditorWorldTextureData::new(
            "composition-base-color-atlas",
            format!(
                "generated://texture-atlas/stylized-nature-base-color?tile_size={TILE_SIZE}&tiles={tile_count}"
            ),
            ATLAS_SIZE,
            ATLAS_SIZE,
            self.base_color_rgba8,
        )?;
        let normal = EditorWorldTextureData::new(
            "composition-normal-atlas",
            format!(
                "generated://texture-atlas/stylized-nature-normal?tile_size={TILE_SIZE}&tiles={tile_count}"
            ),
            ATLAS_SIZE,
            ATLAS_SIZE,
            self.normal_rgba8,
        )?;
        let metallic_roughness = EditorWorldTextureData::new(
            "composition-metallic-roughness-atlas",
            format!(
                "generated://texture-atlas/stylized-nature-metallic-roughness?tile_size={TILE_SIZE}&tiles={tile_count}"
            ),
            ATLAS_SIZE,
            ATLAS_SIZE,
            self.metallic_roughness_rgba8,
        )?;
        Ok(TextureAtlasData {
            base_color,
            normal,
            metallic_roughness,
        })
    }

    fn push_tile(
        &mut self,
        source_path: String,
        image: &gltf::image::Data,
    ) -> Result<AtlasRegion, EngineError> {
        if self.tiles.len() >= MAX_TILES {
            return invalid_composition(
                "atlas.capacity",
                format!("base-color atlas exceeds {MAX_TILES} texture tiles"),
            );
        }
        validate_image(image, &source_path)?;
        let region = AtlasRegion {
            tile_index: self.tiles.len(),
        };
        copy_image_to_tile(&mut self.base_color_rgba8, region, image, &source_path)?;
        self.tiles.push(AtlasTile {
            source_path,
            region,
        });
        Ok(region)
    }
}

fn filled_atlas(pixel: [u8; 4]) -> Vec<u8> {
    let mut rgba8 = Vec::with_capacity((ATLAS_SIZE * ATLAS_SIZE * 4) as usize);
    for _ in 0..(ATLAS_SIZE * ATLAS_SIZE) {
        rgba8.extend_from_slice(&pixel);
    }
    rgba8
}

fn decode_manifest_rgba(
    record: &AssetVaultRecord,
) -> Result<image::ImageBuffer<image::Rgba<u8>, Vec<u8>>, EngineError> {
    let image = image::ImageReader::open(&record.absolute_path)
        .map_err(|error| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.composition.atlas.open_image".to_string(),
            reason: format!(
                "{} failed image open: {error}",
                record.absolute_path.display()
            ),
        })?
        .decode()
        .map_err(|error| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.composition.atlas.decode_image".to_string(),
            reason: format!(
                "{} failed image decode: {error}",
                record.absolute_path.display()
            ),
        })?
        .to_rgba8();
    validate_rgba_image(
        image.width(),
        image.height(),
        image.as_raw(),
        &record.relative_path,
    )?;
    Ok(image)
}

fn copy_image_to_tile(
    target: &mut [u8],
    region: AtlasRegion,
    image: &gltf::image::Data,
    source_path: &str,
) -> Result<(), EngineError> {
    let tile_col = region.tile_index as u32 % ATLAS_COLUMNS;
    let tile_row = region.tile_index as u32 / ATLAS_COLUMNS;
    for y in 0..TILE_SIZE {
        let src_y = y * image.height / TILE_SIZE;
        for x in 0..TILE_SIZE {
            let src_x = x * image.width / TILE_SIZE;
            let rgba = rgba_pixel(image, src_x, src_y, source_path)?;
            write_tile_pixel(target, tile_col, tile_row, x, y, rgba);
        }
    }
    Ok(())
}

fn copy_rgba_to_tile(
    target: &mut [u8],
    region: AtlasRegion,
    width: u32,
    height: u32,
    pixels: &[u8],
    source_path: &str,
) -> Result<(), EngineError> {
    let tile_col = region.tile_index as u32 % ATLAS_COLUMNS;
    let tile_row = region.tile_index as u32 / ATLAS_COLUMNS;
    for y in 0..TILE_SIZE {
        let src_y = y * height / TILE_SIZE;
        for x in 0..TILE_SIZE {
            let src_x = x * width / TILE_SIZE;
            let rgba = rgba_manifest_pixel(width, height, pixels, src_x, src_y, source_path)?;
            write_tile_pixel(target, tile_col, tile_row, x, y, rgba);
        }
    }
    Ok(())
}

fn copy_metallic_roughness_to_tile(
    target: &mut [u8],
    region: AtlasRegion,
    width: u32,
    height: u32,
    pixels: &[u8],
    source_path: &str,
    source: MetallicRoughnessSource,
) -> Result<(), EngineError> {
    let tile_col = region.tile_index as u32 % ATLAS_COLUMNS;
    let tile_row = region.tile_index as u32 / ATLAS_COLUMNS;
    for y in 0..TILE_SIZE {
        let src_y = y * height / TILE_SIZE;
        for x in 0..TILE_SIZE {
            let src_x = x * width / TILE_SIZE;
            let rgba = rgba_manifest_pixel(width, height, pixels, src_x, src_y, source_path)?;
            let packed = match source {
                MetallicRoughnessSource::Arm => rgba,
                MetallicRoughnessSource::RoughnessOnly => [255, rgba[1], 0, 255],
            };
            write_tile_pixel(target, tile_col, tile_row, x, y, packed);
        }
    }
    Ok(())
}

fn write_tile_pixel(
    target: &mut [u8],
    tile_col: u32,
    tile_row: u32,
    x: u32,
    y: u32,
    rgba: [u8; 4],
) {
    let dst_x = tile_col * TILE_SIZE + x;
    let dst_y = tile_row * TILE_SIZE + y;
    let dst = ((dst_y * ATLAS_SIZE + dst_x) * 4) as usize;
    target[dst..dst + 4].copy_from_slice(&rgba);
}

fn validate_rgba_image(
    width: u32,
    height: u32,
    pixels: &[u8],
    source_path: &str,
) -> Result<(), EngineError> {
    if width == 0 || height == 0 {
        return invalid_composition("atlas.image", format!("{source_path} has zero dimensions"));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|count| count.checked_mul(4))
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.composition.atlas.image.bytes".to_string(),
            reason: format!("{source_path} dimensions overflow byte count"),
        })?;
    if pixels.len() != expected {
        return invalid_composition(
            "atlas.image.bytes",
            format!(
                "{source_path} decoded RGBA byte count {} != expected {expected}",
                pixels.len()
            ),
        );
    }
    Ok(())
}

fn rgba_manifest_pixel(
    width: u32,
    height: u32,
    pixels: &[u8],
    x: u32,
    y: u32,
    source_path: &str,
) -> Result<[u8; 4], EngineError> {
    if x >= width || y >= height {
        return invalid_composition(
            "atlas.image.coordinates",
            format!("{source_path} sample coordinate {x},{y} exceeds image dimensions"),
        );
    }
    let offset = ((y as usize * width as usize) + x as usize) * 4;
    Ok([
        pixels[offset],
        pixels[offset + 1],
        pixels[offset + 2],
        pixels[offset + 3],
    ])
}

fn validate_image(image: &gltf::image::Data, source_path: &str) -> Result<(), EngineError> {
    if image.width == 0 || image.height == 0 {
        return invalid_composition("atlas.image", format!("{source_path} has zero dimensions"));
    }
    let pixel_count = (image.width as usize)
        .checked_mul(image.height as usize)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.composition.atlas.image.size".to_string(),
            reason: format!("{source_path} dimensions overflow pixel count"),
        })?;
    let channels = match image.format {
        gltf::image::Format::R8G8B8A8 => 4,
        gltf::image::Format::R8G8B8 => 3,
        format => {
            return invalid_composition(
                "atlas.image.format",
                format!("{source_path} uses unsupported base-color format {format:?}"),
            );
        }
    };
    let expected =
        pixel_count
            .checked_mul(channels)
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.asset_scene.composition.atlas.image.bytes".to_string(),
                reason: format!("{source_path} dimensions overflow byte count"),
            })?;
    if image.pixels.len() != expected {
        return invalid_composition(
            "atlas.image.bytes",
            format!(
                "{source_path} decoded byte count {} != expected {expected}",
                image.pixels.len()
            ),
        );
    }
    Ok(())
}

fn rgba_pixel(
    image: &gltf::image::Data,
    x: u32,
    y: u32,
    source_path: &str,
) -> Result<[u8; 4], EngineError> {
    if x >= image.width || y >= image.height {
        return invalid_composition(
            "atlas.image.coordinates",
            format!("{source_path} sample coordinate {x},{y} exceeds image dimensions"),
        );
    }
    let pixel = (y as usize * image.width as usize) + x as usize;
    match image.format {
        gltf::image::Format::R8G8B8A8 => {
            let offset = pixel * 4;
            Ok([
                image.pixels[offset],
                image.pixels[offset + 1],
                image.pixels[offset + 2],
                image.pixels[offset + 3],
            ])
        }
        gltf::image::Format::R8G8B8 => {
            let offset = pixel * 3;
            Ok([
                image.pixels[offset],
                image.pixels[offset + 1],
                image.pixels[offset + 2],
                255,
            ])
        }
        format => invalid_composition(
            "atlas.image.format",
            format!("{source_path} uses unsupported base-color format {format:?}"),
        ),
    }
}

fn image_source_relative_path(scene_source_relative_path: &str, image: &gltf::Image<'_>) -> String {
    match image.source() {
        gltf::image::Source::Uri { uri, .. } => {
            if uri.starts_with("data:") {
                format!("{}#image[{}]", scene_source_relative_path, image.index())
            } else if let Some((parent, _)) = scene_source_relative_path.rsplit_once('/') {
                format!("{parent}/{uri}").replace('\\', "/")
            } else {
                uri.replace('\\', "/")
            }
        }
        gltf::image::Source::View { .. } => {
            format!("{}#image[{}]", scene_source_relative_path, image.index())
        }
    }
}
