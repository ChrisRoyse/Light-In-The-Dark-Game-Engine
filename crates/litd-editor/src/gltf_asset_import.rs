use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use litd_engine::EngineError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    asset_products::{AssetProduct, AssetProductKind},
    gltf_validation::validate_gltf_source,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GltfAssetImportReceipt {
    pub schema: String,
    pub source_relative_path: String,
    pub source_absolute_path: String,
    pub source_sha256: String,
    pub verified_file_sha256: String,
    pub source_bytes: u64,
    pub extension: String,
    pub dependency_count: usize,
    pub dependencies: Vec<String>,
    pub scene_count: usize,
    pub default_scene_index: Option<usize>,
    pub node_count: usize,
    pub mesh_count: usize,
    pub primitive_count: usize,
    pub material_count: usize,
    pub texture_count: usize,
    pub sampler_count: usize,
    pub image_count: usize,
    pub unique_material_texture_set_count: usize,
    pub vertex_count: usize,
    pub index_count: usize,
    pub triangle_count: usize,
    pub skin_count: usize,
    pub joint_count: usize,
    pub skinned_node_count: usize,
    pub skinned_vertex_count: usize,
    pub weighted_vertex_count: usize,
    pub inverse_bind_matrix_count: usize,
    pub animation_count: usize,
    pub animation_channel_count: usize,
    pub animation_sampler_count: usize,
    pub morph_target_count: usize,
    pub morph_position_count: usize,
    pub morph_normal_count: usize,
    pub morph_tangent_count: usize,
    pub materials: Vec<GltfMaterialImport>,
    pub primitives: Vec<GltfPrimitiveImport>,
    pub skins: Vec<GltfSkinImport>,
    pub animations: Vec<GltfAnimationImport>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GltfMaterialImport {
    pub material_index: usize,
    pub name: Option<String>,
    pub alpha_mode: String,
    pub double_sided: bool,
    pub base_color_factor: [f32; 4],
    pub metallic_factor: f32,
    pub roughness_factor: f32,
    pub base_color_texture_source_path: Option<String>,
    pub normal_texture_source_path: Option<String>,
    pub metallic_roughness_texture_source_path: Option<String>,
    pub emissive_texture_source_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GltfPrimitiveImport {
    pub mesh_index: usize,
    pub primitive_index: usize,
    pub material_index: Option<usize>,
    pub mode: String,
    pub vertex_count: usize,
    pub index_count: usize,
    pub triangle_count: usize,
    pub has_normals: bool,
    pub has_tangents: bool,
    pub texcoord_0_count: usize,
    pub joint_set_count: usize,
    pub weight_set_count: usize,
    pub skinned_vertex_count: usize,
    pub weighted_vertex_count: usize,
    pub morph_target_count: usize,
    pub morph_position_count: usize,
    pub morph_normal_count: usize,
    pub morph_tangent_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GltfSkinImport {
    pub skin_index: usize,
    pub name: Option<String>,
    pub skeleton_root: Option<String>,
    pub joint_count: usize,
    pub inverse_bind_matrix_count: usize,
    pub joint_names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GltfAnimationImport {
    pub clip_index: usize,
    pub name: String,
    pub duration_ms: u32,
    pub channel_count: usize,
    pub sampler_count: usize,
    pub node_transform_channel_count: usize,
    pub morph_weight_channel_count: usize,
    pub output_sample_count: usize,
    pub target_summary: String,
}

pub fn import_gltf_asset_receipt(
    product: &AssetProduct,
) -> Result<GltfAssetImportReceipt, EngineError> {
    product.validate()?;
    if product.product_kind != AssetProductKind::Mesh {
        return invalid_import("product.kind", "glTF import requires a mesh product");
    }
    let extension = Path::new(&product.source_relative_path)
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.gltf_import.source.extension".to_string(),
            reason: "glTF source has no extension".to_string(),
        })?;
    if !matches!(extension.as_str(), "gltf" | "glb") {
        return invalid_import("source.extension", "expected .gltf or .glb source");
    }

    let source_path = Path::new(&product.source_absolute_path);
    let verified_file_sha256 = verify_product_hash(source_path, product)?;
    let validation = validate_gltf_source(source_path, &product.source_relative_path)?;
    let (document, buffers, images) =
        gltf::import(source_path).map_err(|error| EngineError::UiRenderInvalidConfig {
            field: "editor.gltf_import.import".to_string(),
            reason: format!(
                "{} failed semantic glTF import: {error}",
                source_path.display()
            ),
        })?;

    let materials = document
        .materials()
        .map(|material| import_material(&product.source_relative_path, material))
        .collect::<Result<Vec<_>, _>>()?;
    let skins = document
        .skins()
        .map(|skin| import_skin(skin, &buffers))
        .collect::<Result<Vec<_>, _>>()?;
    let animations = document
        .animations()
        .map(|animation| import_animation(animation, &buffers, &product.source_relative_path))
        .collect::<Result<Vec<_>, _>>()?;

    let mut material_texture_sets = BTreeSet::new();
    let mut primitives = Vec::new();
    for mesh in document.meshes() {
        validate_mesh_morph_weights(&mesh)?;
        for primitive in mesh.primitives() {
            material_texture_sets.insert(material_texture_key(
                &product.source_relative_path,
                &primitive.material(),
            ));
            primitives.push(import_primitive(mesh.index(), primitive, &buffers)?);
        }
    }

    let vertex_count = primitives
        .iter()
        .map(|primitive| primitive.vertex_count)
        .sum();
    let index_count = primitives
        .iter()
        .map(|primitive| primitive.index_count)
        .sum();
    let primitive_count = primitives.len();
    if validation.index_count != index_count || validation.primitive_count != primitive_count {
        return invalid_import(
            "buffer_counts",
            format!(
                "validated counts primitives={} indices={} do not match semantic import primitives={} indices={}",
                validation.primitive_count, validation.index_count, primitive_count, index_count
            ),
        );
    }

    Ok(GltfAssetImportReceipt {
        schema: "litd.gltf_asset_import_receipt.v1".to_string(),
        source_relative_path: product.source_relative_path.clone(),
        source_absolute_path: product.source_absolute_path.clone(),
        source_sha256: product.source_sha256.clone(),
        verified_file_sha256,
        source_bytes: product.source_bytes,
        extension,
        dependency_count: validation.dependencies.len(),
        dependencies: validation.dependencies,
        scene_count: document.scenes().count(),
        default_scene_index: document.default_scene().map(|scene| scene.index()),
        node_count: document.nodes().count(),
        mesh_count: document.meshes().count(),
        primitive_count,
        material_count: document.materials().count(),
        texture_count: document.textures().count(),
        sampler_count: document.samplers().count(),
        image_count: images.len(),
        unique_material_texture_set_count: material_texture_sets.len(),
        vertex_count,
        index_count,
        triangle_count: index_count / 3,
        skin_count: skins.len(),
        joint_count: skins.iter().map(|skin| skin.joint_count).sum(),
        skinned_node_count: document
            .nodes()
            .filter(|node| node.skin().is_some())
            .count(),
        skinned_vertex_count: primitives
            .iter()
            .map(|primitive| primitive.skinned_vertex_count)
            .sum(),
        weighted_vertex_count: primitives
            .iter()
            .map(|primitive| primitive.weighted_vertex_count)
            .sum(),
        inverse_bind_matrix_count: skins
            .iter()
            .map(|skin| skin.inverse_bind_matrix_count)
            .sum(),
        animation_count: animations.len(),
        animation_channel_count: animations
            .iter()
            .map(|animation| animation.channel_count)
            .sum(),
        animation_sampler_count: animations
            .iter()
            .map(|animation| animation.sampler_count)
            .sum(),
        morph_target_count: primitives
            .iter()
            .map(|primitive| primitive.morph_target_count)
            .sum(),
        morph_position_count: primitives
            .iter()
            .map(|primitive| primitive.morph_position_count)
            .sum(),
        morph_normal_count: primitives
            .iter()
            .map(|primitive| primitive.morph_normal_count)
            .sum(),
        morph_tangent_count: primitives
            .iter()
            .map(|primitive| primitive.morph_tangent_count)
            .sum(),
        materials,
        primitives,
        skins,
        animations,
    })
}

fn verify_product_hash(source_path: &Path, product: &AssetProduct) -> Result<String, EngineError> {
    let bytes = fs::read(source_path).map_err(|error| EngineError::UiRenderInvalidConfig {
        field: "editor.gltf_import.source.read".to_string(),
        reason: format!("failed to read {}: {error}", source_path.display()),
    })?;
    if bytes.len() as u64 != product.source_bytes {
        return invalid_import(
            "source.bytes",
            format!(
                "{} manifest bytes {} != actual {}",
                product.source_relative_path,
                product.source_bytes,
                bytes.len()
            ),
        );
    }
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let hash = format!("{:x}", hasher.finalize());
    if hash != product.source_sha256 {
        return invalid_import(
            "source.sha256",
            format!(
                "{} manifest sha256 {} != actual {}",
                product.source_relative_path, product.source_sha256, hash
            ),
        );
    }
    Ok(hash)
}

fn import_material(
    scene_source_relative_path: &str,
    material: gltf::Material<'_>,
) -> Result<GltfMaterialImport, EngineError> {
    let pbr = material.pbr_metallic_roughness();
    let base_color_factor = pbr.base_color_factor();
    let metallic_factor = pbr.metallic_factor();
    let roughness_factor = pbr.roughness_factor();
    if base_color_factor.iter().any(|value| !value.is_finite())
        || !metallic_factor.is_finite()
        || !roughness_factor.is_finite()
    {
        return invalid_import("material.factor", "PBR material factor is not finite");
    }
    Ok(GltfMaterialImport {
        material_index: material
            .index()
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.gltf_import.material.index".to_string(),
                reason: "explicit material import received the default material".to_string(),
            })?,
        name: material.name().map(str::to_string),
        alpha_mode: format!("{:?}", material.alpha_mode()),
        double_sided: material.double_sided(),
        base_color_factor,
        metallic_factor,
        roughness_factor,
        base_color_texture_source_path: pbr
            .base_color_texture()
            .map(|texture| texture_source_path(scene_source_relative_path, texture.texture())),
        normal_texture_source_path: material
            .normal_texture()
            .map(|texture| texture_source_path(scene_source_relative_path, texture.texture())),
        metallic_roughness_texture_source_path: pbr
            .metallic_roughness_texture()
            .map(|texture| texture_source_path(scene_source_relative_path, texture.texture())),
        emissive_texture_source_path: material
            .emissive_texture()
            .map(|texture| texture_source_path(scene_source_relative_path, texture.texture())),
    })
}

fn import_skin(
    skin: gltf::Skin<'_>,
    buffers: &[gltf::buffer::Data],
) -> Result<GltfSkinImport, EngineError> {
    let joint_names = skin
        .joints()
        .map(|joint| {
            joint
                .name()
                .map(str::to_string)
                .unwrap_or_else(|| format!("node{}", joint.index()))
        })
        .collect::<Vec<_>>();
    if joint_names.is_empty() {
        return invalid_import(
            "skin.joints",
            format!("skin {} has no joints", skin.index()),
        );
    }
    let inverse_bind_matrix_count = match skin
        .reader(|buffer| Some(&buffers[buffer.index()]))
        .read_inverse_bind_matrices()
    {
        Some(read) => {
            let mut count = 0;
            for matrix in read {
                for column in matrix {
                    for value in column {
                        if !value.is_finite() {
                            return invalid_import(
                                "skin.inverse_bind_matrices",
                                format!(
                                    "skin {} contains a non-finite inverse bind matrix",
                                    skin.index()
                                ),
                            );
                        }
                    }
                }
                count += 1;
            }
            if count != joint_names.len() {
                return invalid_import(
                    "skin.inverse_bind_matrices",
                    format!(
                        "skin {} inverse bind matrix count {} != joint count {}",
                        skin.index(),
                        count,
                        joint_names.len()
                    ),
                );
            }
            count
        }
        None => 0,
    };
    Ok(GltfSkinImport {
        skin_index: skin.index(),
        name: skin.name().map(str::to_string),
        skeleton_root: skin.skeleton().map(|node| {
            node.name()
                .map(str::to_string)
                .unwrap_or_else(|| format!("node{}", node.index()))
        }),
        joint_count: joint_names.len(),
        inverse_bind_matrix_count,
        joint_names,
    })
}

fn import_animation(
    animation: gltf::Animation<'_>,
    buffers: &[gltf::buffer::Data],
    source_relative_path: &str,
) -> Result<GltfAnimationImport, EngineError> {
    let clip_index = animation.index();
    let name = animation
        .name()
        .filter(|name| !name.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("animation_{clip_index}"));
    let mut duration_secs = 0.0_f32;
    let mut targets = Vec::new();
    let mut node_transform_channel_count = 0;
    let mut morph_weight_channel_count = 0;
    let mut output_sample_count = 0;
    let channel_count = animation.channels().count();
    if channel_count == 0 {
        return invalid_import(
            "animation.channels",
            format!("{source_relative_path} animation '{name}' has no channels"),
        );
    }
    for channel in animation.channels() {
        let reader = channel.reader(|buffer| Some(&buffers[buffer.index()]));
        let inputs = reader
            .read_inputs()
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.gltf_import.animation.inputs".to_string(),
                reason: format!("{source_relative_path} animation '{name}' has no time input"),
            })?;
        let mut previous_time = None;
        let mut input_count = 0;
        for time in inputs {
            if !time.is_finite() || time < 0.0 {
                return invalid_import(
                    "animation.time",
                    format!("{source_relative_path} animation '{name}' has invalid time"),
                );
            }
            if let Some(previous) = previous_time
                && time < previous
            {
                return invalid_import(
                    "animation.time",
                    format!("{source_relative_path} animation '{name}' time input is not sorted"),
                );
            }
            previous_time = Some(time);
            duration_secs = duration_secs.max(time);
            input_count += 1;
        }
        if input_count == 0 {
            return invalid_import(
                "animation.time",
                format!("{source_relative_path} animation '{name}' has no keyframes"),
            );
        }
        let property = channel.target().property();
        match property {
            gltf::animation::Property::MorphTargetWeights => morph_weight_channel_count += 1,
            _ => node_transform_channel_count += 1,
        }
        let outputs = reader
            .read_outputs()
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.gltf_import.animation.outputs".to_string(),
                reason: format!("{source_relative_path} animation '{name}' has no output samples"),
            })?;
        output_sample_count += validate_animation_outputs(outputs, source_relative_path, &name)?;
        targets.push(format!(
            "node{}:{:?}:{:?}",
            channel.target().node().index(),
            property,
            channel.sampler().interpolation()
        ));
    }
    Ok(GltfAnimationImport {
        clip_index,
        name,
        duration_ms: (duration_secs * 1000.0).round() as u32,
        channel_count,
        sampler_count: animation.samplers().count(),
        node_transform_channel_count,
        morph_weight_channel_count,
        output_sample_count,
        target_summary: targets.join("|"),
    })
}

fn validate_animation_outputs(
    outputs: gltf::animation::util::ReadOutputs<'_>,
    source_relative_path: &str,
    name: &str,
) -> Result<usize, EngineError> {
    let count = match outputs {
        gltf::animation::util::ReadOutputs::Translations(read) => {
            validate_vec3_iter(read, "animation.outputs", source_relative_path)?
        }
        gltf::animation::util::ReadOutputs::Scales(read) => {
            validate_vec3_iter(read, "animation.outputs", source_relative_path)?
        }
        gltf::animation::util::ReadOutputs::Rotations(read) => {
            let mut count = 0;
            for rotation in read.into_f32() {
                if rotation.iter().any(|value| !value.is_finite())
                    || rotation.iter().all(|value| value.abs() <= f32::EPSILON)
                {
                    return invalid_import(
                        "animation.outputs",
                        format!("{source_relative_path} animation '{name}' has invalid rotation"),
                    );
                }
                count += 1;
            }
            count
        }
        gltf::animation::util::ReadOutputs::MorphTargetWeights(read) => {
            let mut count = 0;
            for weight in read.into_f32() {
                if !weight.is_finite() {
                    return invalid_import(
                        "animation.outputs",
                        format!(
                            "{source_relative_path} animation '{name}' has invalid morph weight"
                        ),
                    );
                }
                count += 1;
            }
            count
        }
    };
    if count == 0 {
        return invalid_import(
            "animation.outputs",
            format!("{source_relative_path} animation '{name}' has empty outputs"),
        );
    }
    Ok(count)
}

fn import_primitive(
    mesh_index: usize,
    primitive: gltf::Primitive<'_>,
    buffers: &[gltf::buffer::Data],
) -> Result<GltfPrimitiveImport, EngineError> {
    if primitive.mode() != gltf::mesh::Mode::Triangles {
        return invalid_import(
            "primitive.mode",
            format!(
                "mesh {mesh_index} primitive {} uses unsupported mode {:?}",
                primitive.index(),
                primitive.mode()
            ),
        );
    }
    let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));
    let positions = reader
        .read_positions()
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.gltf_import.primitive.positions".to_string(),
            reason: format!(
                "mesh {mesh_index} primitive {} is missing POSITION data",
                primitive.index()
            ),
        })?;
    let vertex_count = validate_vec3_iter(positions, "primitive.positions", "POSITION")?;
    if vertex_count == 0 {
        return invalid_import("primitive.positions", "POSITION accessor is empty");
    }
    let index_count = reader
        .read_indices()
        .map(|read| read.into_u32().count())
        .unwrap_or(vertex_count);
    if index_count == 0 || index_count % 3 != 0 {
        return invalid_import(
            "primitive.indices",
            format!(
                "mesh {mesh_index} primitive {} index count {} is not non-empty triangles",
                primitive.index(),
                index_count
            ),
        );
    }
    let has_normals = match reader.read_normals() {
        Some(read) => {
            let count = validate_vec3_iter(read, "primitive.normals", "NORMAL")?;
            if count != vertex_count {
                return invalid_import(
                    "primitive.normals",
                    "NORMAL count must match POSITION count",
                );
            }
            true
        }
        None => false,
    };
    let has_tangents = match reader.read_tangents() {
        Some(read) => {
            let mut count = 0;
            for tangent in read {
                if tangent.iter().any(|value| !value.is_finite()) {
                    return invalid_import(
                        "primitive.tangents",
                        "TANGENT contains non-finite data",
                    );
                }
                count += 1;
            }
            if count != vertex_count {
                return invalid_import(
                    "primitive.tangents",
                    "TANGENT count must match POSITION count",
                );
            }
            true
        }
        None => false,
    };
    let texcoord_0_count = match reader.read_tex_coords(0) {
        Some(read) => {
            let mut count = 0;
            for texcoord in read.into_f32() {
                if texcoord.iter().any(|value| !value.is_finite()) {
                    return invalid_import(
                        "primitive.texcoord_0",
                        "TEXCOORD_0 contains non-finite data",
                    );
                }
                count += 1;
            }
            if count != vertex_count {
                return invalid_import(
                    "primitive.texcoord_0",
                    "TEXCOORD_0 count must match POSITION count",
                );
            }
            count
        }
        None => 0,
    };
    let (joint_set_count, weight_set_count, skinned_vertex_count, weighted_vertex_count) =
        import_joint_weight_sets(&reader, vertex_count)?;
    let (morph_target_count, morph_position_count, morph_normal_count, morph_tangent_count) =
        import_morph_targets(&reader, vertex_count)?;

    Ok(GltfPrimitiveImport {
        mesh_index,
        primitive_index: primitive.index(),
        material_index: primitive.material().index(),
        mode: format!("{:?}", primitive.mode()),
        vertex_count,
        index_count,
        triangle_count: index_count / 3,
        has_normals,
        has_tangents,
        texcoord_0_count,
        joint_set_count,
        weight_set_count,
        skinned_vertex_count,
        weighted_vertex_count,
        morph_target_count,
        morph_position_count,
        morph_normal_count,
        morph_tangent_count,
    })
}

fn import_joint_weight_sets<'a, 's, F>(
    reader: &gltf::mesh::Reader<'a, 's, F>,
    vertex_count: usize,
) -> Result<(usize, usize, usize, usize), EngineError>
where
    F: Clone + Fn(gltf::Buffer<'a>) -> Option<&'s [u8]>,
{
    let mut joint_set_count = 0;
    let mut weight_set_count = 0;
    let mut skinned_vertex_count = 0;
    let mut weighted_vertex_count = 0;
    for set in 0..4 {
        let joints = reader
            .read_joints(set)
            .map(|read| read.into_u16().collect::<Vec<_>>());
        let weights = reader
            .read_weights(set)
            .map(|read| read.into_f32().collect::<Vec<_>>());
        match (joints, weights) {
            (None, None) => {}
            (Some(_), None) | (None, Some(_)) => {
                return invalid_import(
                    "primitive.skinning",
                    format!("JOINTS_{set} and WEIGHTS_{set} must be present together"),
                );
            }
            (Some(joints), Some(weights)) => {
                if joints.len() != vertex_count || weights.len() != vertex_count {
                    return invalid_import(
                        "primitive.skinning",
                        format!(
                            "JOINTS_{set}/WEIGHTS_{set} counts must match POSITION count {vertex_count}"
                        ),
                    );
                }
                joint_set_count += 1;
                weight_set_count += 1;
                for (joint, weight) in joints.iter().zip(weights.iter()) {
                    if weight.iter().any(|value| !value.is_finite()) {
                        return invalid_import(
                            "primitive.skinning",
                            format!("WEIGHTS_{set} contains non-finite data"),
                        );
                    }
                    if joint.iter().any(|value| *value > 0) {
                        skinned_vertex_count += 1;
                    }
                    if weight.iter().any(|value| *value > 0.0) {
                        weighted_vertex_count += 1;
                    }
                }
            }
        }
    }
    Ok((
        joint_set_count,
        weight_set_count,
        skinned_vertex_count,
        weighted_vertex_count,
    ))
}

fn import_morph_targets<'a, 's, F>(
    reader: &gltf::mesh::Reader<'a, 's, F>,
    vertex_count: usize,
) -> Result<(usize, usize, usize, usize), EngineError>
where
    F: Clone + Fn(gltf::Buffer<'a>) -> Option<&'s [u8]>,
{
    let mut morph_target_count = 0;
    let mut morph_position_count = 0;
    let mut morph_normal_count = 0;
    let mut morph_tangent_count = 0;
    for (positions, normals, tangents) in reader.read_morph_targets() {
        morph_target_count += 1;
        if let Some(read) = positions {
            let count = validate_vec3_iter(read, "primitive.morph.positions", "morph POSITION")?;
            if count != vertex_count {
                return invalid_import(
                    "primitive.morph.positions",
                    "morph POSITION count must match POSITION count",
                );
            }
            morph_position_count += count;
        }
        if let Some(read) = normals {
            let count = validate_vec3_iter(read, "primitive.morph.normals", "morph NORMAL")?;
            if count != vertex_count {
                return invalid_import(
                    "primitive.morph.normals",
                    "morph NORMAL count must match POSITION count",
                );
            }
            morph_normal_count += count;
        }
        if let Some(read) = tangents {
            let count = validate_vec3_iter(read, "primitive.morph.tangents", "morph TANGENT")?;
            if count != vertex_count {
                return invalid_import(
                    "primitive.morph.tangents",
                    "morph TANGENT count must match POSITION count",
                );
            }
            morph_tangent_count += count;
        }
    }
    Ok((
        morph_target_count,
        morph_position_count,
        morph_normal_count,
        morph_tangent_count,
    ))
}

fn validate_mesh_morph_weights(mesh: &gltf::Mesh<'_>) -> Result<(), EngineError> {
    let morph_target_count = mesh
        .primitives()
        .map(|primitive| primitive.morph_targets().count())
        .max()
        .unwrap_or(0);
    if let Some(weights) = mesh.weights() {
        if weights.iter().any(|value| !value.is_finite()) {
            return invalid_import(
                "mesh.weights",
                format!("mesh {} has non-finite weights", mesh.index()),
            );
        }
        if morph_target_count > 0 && weights.len() != morph_target_count {
            return invalid_import(
                "mesh.weights",
                format!(
                    "mesh {} default weight count {} != morph target count {}",
                    mesh.index(),
                    weights.len(),
                    morph_target_count
                ),
            );
        }
    }
    Ok(())
}

fn validate_vec3_iter(
    iter: impl IntoIterator<Item = [f32; 3]>,
    field: &str,
    label: &str,
) -> Result<usize, EngineError> {
    let mut count = 0;
    for value in iter {
        if value.iter().any(|component| !component.is_finite()) {
            return invalid_import(field, format!("{label} contains non-finite data"));
        }
        count += 1;
    }
    Ok(count)
}

fn material_texture_key(scene_source_relative_path: &str, material: &gltf::Material<'_>) -> String {
    let pbr = material.pbr_metallic_roughness();
    let base = pbr
        .base_color_texture()
        .map(|texture| texture_source_path(scene_source_relative_path, texture.texture()))
        .unwrap_or_else(|| "generated://editor/gltf/base_color_texture".to_string());
    let normal = material
        .normal_texture()
        .map(|texture| texture_source_path(scene_source_relative_path, texture.texture()))
        .unwrap_or_else(|| "generated://editor/gltf/normal_texture".to_string());
    let mr = pbr
        .metallic_roughness_texture()
        .map(|texture| texture_source_path(scene_source_relative_path, texture.texture()))
        .unwrap_or_else(|| "generated://editor/gltf/metallic_roughness_texture".to_string());
    format!("base={base};normal={normal};mr={mr}")
}

fn texture_source_path(scene_source_relative_path: &str, texture: gltf::Texture<'_>) -> String {
    let image = texture.source();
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

fn invalid_import<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(EngineError::UiRenderInvalidConfig {
        field: format!("editor.gltf_import.{}", field.into()),
        reason: reason.into(),
    })
}

#[allow(dead_code)]
fn _canonical_path(path: &Path) -> Result<PathBuf, EngineError> {
    path.canonicalize()
        .map_err(|error| EngineError::UiRenderInvalidConfig {
            field: "editor.gltf_import.source.path".to_string(),
            reason: format!("failed to canonicalize {}: {error}", path.display()),
        })
}

#[cfg(test)]
#[path = "gltf_asset_import_tests.rs"]
mod tests;
