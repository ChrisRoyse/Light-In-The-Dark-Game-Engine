//! Auto-texture / PBR material generation for a generated mesh (#791).
//!
//! Derives a metallic-roughness PBR map set from a concept-art image, binds it into the engine's
//! own [`PbrMaterial`] (the exact type the wgpu renderer consumes), validates it against the
//! engine's material constraints, and proves it renders by running the engine's software
//! Cook-Torrance/GGX [`shade`] path (the same math as `material_pbr.wgsl`). That software shade is
//! a headless, 100%-proof readback that the material is valid and produces finite radiance; the
//! live-GPU pixel render is a T4 claim deferred to the main session per FSV doctrine (#800 sec 5).
//!
//! Invalid maps fail loud: an out-of-range factor, a missing required slot, or a non-finite
//! shading input surfaces as [`AssetGenError::MaterialInvalid`], never a silent default.

use litd_hash::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::{
    math::{Vec3, Vec4},
    render::material::{
        shade, IblEnvironment, PbrLight, PbrMaterial, PbrSample, TextureBinding, TextureSlot,
    },
    EngineError,
};

use super::{concept_art::GeneratedImage, png_encode, AssetGenError};

/// The core PBR slots the engine requires a generated material to fill.
pub const REQUIRED_SLOTS: [TextureSlot; 4] = [
    TextureSlot::BaseColor,
    TextureSlot::MetallicRoughness,
    TextureSlot::Normal,
    TextureSlot::AmbientOcclusion,
];

/// One derived, content-addressed texture map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratedMap {
    pub slot: TextureSlot,
    pub asset_id: String,
    pub width: u32,
    pub height: u32,
    pub bytes_sha256: String,
    #[serde(skip)]
    pub png: Vec<u8>,
}

/// The full derived map set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PbrMapSet {
    pub base_color: GeneratedMap,
    pub metallic_roughness: GeneratedMap,
    pub normal: GeneratedMap,
    pub ambient_occlusion: GeneratedMap,
}

impl PbrMapSet {
    pub fn iter(&self) -> impl Iterator<Item = &GeneratedMap> {
        [
            &self.base_color,
            &self.metallic_roughness,
            &self.normal,
            &self.ambient_occlusion,
        ]
        .into_iter()
    }
}

/// A single proof sample from the software shade path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShadeSample {
    pub label: String,
    pub direct: [f32; 3],
    pub ibl: [f32; 3],
    pub color: [f32; 3],
    pub finite: bool,
}

/// The result of auto-materialing a mesh: the engine material, its maps, and shade proof samples.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutoMaterialReport {
    pub material: PbrMaterial,
    pub maps: PbrMapSet,
    pub shade_samples: Vec<ShadeSample>,
    pub all_samples_finite: bool,
}

/// Derive a metallic-roughness PBR map set from a concept-art image.
pub fn derive_pbr_maps(image: &GeneratedImage) -> Result<PbrMapSet, AssetGenError> {
    let (w, h) = (image.width, image.height);
    let luminance = |x: u32, y: u32| -> f32 {
        let idx = (y as usize * w as usize + x as usize) * 4;
        let r = image.rgba[idx] as f32;
        let g = image.rgba[idx + 1] as f32;
        let b = image.rgba[idx + 2] as f32;
        (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0
    };

    // Base colour: the image RGB forced opaque (albedo has no alpha meaning here).
    let mut base = image.rgba.clone();
    for px in base.chunks_exact_mut(4) {
        px[3] = 255;
    }

    let mut mr = vec![0u8; base.len()];
    let mut normal = vec![0u8; base.len()];
    let mut ao = vec![0u8; base.len()];
    for y in 0..h {
        for x in 0..w {
            let idx = (y as usize * w as usize + x as usize) * 4;
            let l = luminance(x, y);

            // Metallic-roughness (glTF packing: G=roughness, B=metallic). Darker -> rougher.
            let roughness = (1.0 - 0.6 * l).clamp(0.05, 1.0);
            let metallic = if l > 0.75 { 0.6 } else { 0.0 };
            mr[idx] = 0;
            mr[idx + 1] = (roughness * 255.0) as u8;
            mr[idx + 2] = (metallic * 255.0) as u8;
            mr[idx + 3] = 255;

            // Normal from luminance height field via a Sobel-lite central difference.
            let dx = luminance((x + 1).min(w - 1), y) - luminance(x.saturating_sub(1), y);
            let dy = luminance(x, (y + 1).min(h - 1)) - luminance(x, y.saturating_sub(1));
            let n = Vec3::new(-dx, -dy, 1.0).normalize();
            normal[idx] = ((n.x * 0.5 + 0.5) * 255.0) as u8;
            normal[idx + 1] = ((n.y * 0.5 + 0.5) * 255.0) as u8;
            normal[idx + 2] = ((n.z * 0.5 + 0.5) * 255.0) as u8;
            normal[idx + 3] = 255;

            // Ambient occlusion: darker regions read as more occluded.
            let occ = (0.4 + 0.6 * l).clamp(0.0, 1.0);
            let v = (occ * 255.0) as u8;
            ao[idx] = v;
            ao[idx + 1] = v;
            ao[idx + 2] = v;
            ao[idx + 3] = 255;
        }
    }

    Ok(PbrMapSet {
        base_color: pack_map(TextureSlot::BaseColor, "basecolor", w, h, base)?,
        metallic_roughness: pack_map(TextureSlot::MetallicRoughness, "mr", w, h, mr)?,
        normal: pack_map(TextureSlot::Normal, "normal", w, h, normal)?,
        ambient_occlusion: pack_map(TextureSlot::AmbientOcclusion, "ao", w, h, ao)?,
    })
}

fn pack_map(
    slot: TextureSlot,
    tag: &str,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
) -> Result<GeneratedMap, AssetGenError> {
    let png = png_encode::encode_rgba_png(width, height, &rgba).map_err(|reason| {
        AssetGenError::GeneratorOutput {
            generator: format!("pbr_map:{tag}"),
            reason,
        }
    })?;
    let bytes_sha256 = sha256_hex(&png);
    let asset_id = format!("gen-tex/{tag}/{}", &bytes_sha256[..16]);
    Ok(GeneratedMap {
        slot,
        asset_id,
        width,
        height,
        bytes_sha256,
        png,
    })
}

/// Build a validated engine [`PbrMaterial`] from a derived map set with default factors.
pub fn build_material(name: &str, maps: &PbrMapSet) -> Result<PbrMaterial, AssetGenError> {
    let mut material = PbrMaterial::new(name);
    material.base_color_factor = Vec4::ONE;
    material.metallic_factor = 0.1;
    material.roughness_factor = 0.6;
    material.normal_scale = 1.0;
    material.occlusion_strength = 1.0;
    material.emissive_factor = Vec3::ZERO;
    material = material
        .with_texture(TextureBinding::new(
            TextureSlot::BaseColor,
            maps.base_color.asset_id.clone(),
        ))
        .with_texture(TextureBinding::new(
            TextureSlot::MetallicRoughness,
            maps.metallic_roughness.asset_id.clone(),
        ))
        .with_texture(TextureBinding::new(
            TextureSlot::Normal,
            maps.normal.asset_id.clone(),
        ))
        .with_texture(TextureBinding::new(
            TextureSlot::AmbientOcclusion,
            maps.ambient_occlusion.asset_id.clone(),
        ));
    validate_material(&material)?;
    Ok(material)
}

/// Validate a material against engine constraints: factor ranges plus required-slot completeness.
/// This is the loud gate for #791's "invalid maps fail loud".
pub fn validate_material(material: &PbrMaterial) -> Result<(), AssetGenError> {
    material.validate().map_err(material_invalid)?;
    for slot in REQUIRED_SLOTS {
        if !material.has_texture(slot) {
            return Err(AssetGenError::MaterialInvalid(format!(
                "material {:?} is missing required slot {slot:?}",
                material.name
            )));
        }
    }
    Ok(())
}

/// End-to-end: derive maps, build the material, validate, and prove it renders via `shade`.
pub fn auto_material(
    name: &str,
    image: &GeneratedImage,
) -> Result<AutoMaterialReport, AssetGenError> {
    let maps = derive_pbr_maps(image)?;
    let material = build_material(name, &maps)?;
    let shade_samples = shade_proof(&material)?;
    let all_samples_finite = shade_samples.iter().all(|s| s.finite);
    if !all_samples_finite {
        return Err(AssetGenError::MaterialInvalid(format!(
            "material {name} produced non-finite radiance"
        )));
    }
    Ok(AutoMaterialReport {
        material,
        maps,
        shade_samples,
        all_samples_finite,
    })
}

/// Run the engine software shade path over a few representative lighting directions. Any shading
/// error (non-finite input, invalid factor) fails loud.
pub fn shade_proof(material: &PbrMaterial) -> Result<Vec<ShadeSample>, AssetGenError> {
    let samples = [
        ("key_light", Vec3::new(0.0, 0.4, 1.0)),
        ("rim_light", Vec3::new(-0.7, 0.2, 0.4)),
        ("top_light", Vec3::new(0.0, 1.0, 0.2)),
    ];
    let mut out = Vec::new();
    for (label, dir) in samples {
        let result = shade(
            material,
            PbrSample {
                normal: Vec3::Z,
                view: Vec3::Z,
                light: PbrLight {
                    direction_to_light: dir,
                    radiance: Vec3::splat(3.0),
                },
                environment: IblEnvironment::default(),
            },
        )
        .map_err(material_invalid)?;
        let finite = result.color.is_finite() && result.direct.is_finite();
        out.push(ShadeSample {
            label: label.to_string(),
            direct: result.direct.to_array(),
            ibl: result.ibl.to_array(),
            color: result.color.to_array(),
            finite,
        });
    }
    Ok(out)
}

fn material_invalid(err: EngineError) -> AssetGenError {
    AssetGenError::MaterialInvalid(err.to_string())
}
