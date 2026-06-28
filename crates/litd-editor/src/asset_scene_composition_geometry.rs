use std::collections::BTreeSet;

use litd_engine::{
    EngineError,
    math::{Mat4, Quat, Vec2, Vec3},
    render::editor_world::EditorWorldVertex,
};

use crate::{asset_vault::AssetVaultRecord, gltf_validation::validate_gltf_source};

use super::{invalid_composition, texture_atlas::TextureAtlasBuilder};

#[derive(Debug, Clone, Copy)]
pub(super) struct AssetPlacement {
    pub(super) file_name: &'static str,
    pub(super) translation: [f32; 3],
    pub(super) scale: f32,
    pub(super) yaw_degrees: f32,
}

#[derive(Default)]
pub(super) struct CompositionBuild {
    pub(super) vertices: Vec<EditorWorldVertex>,
    pub(super) indices: Vec<u32>,
    pub(super) mesh_primitives: u32,
}

#[derive(Default)]
pub(super) struct CompositionStats {
    pub(super) source_paths: BTreeSet<String>,
    pub(super) material_count: usize,
    pub(super) texture_count: usize,
    pub(super) image_count: usize,
}

pub(super) fn append_asset(
    record: &AssetVaultRecord,
    placement: AssetPlacement,
    build: &mut CompositionBuild,
    texture_atlas: &mut TextureAtlasBuilder,
) -> Result<CompositionStats, EngineError> {
    let validation = validate_gltf_source(&record.absolute_path, &record.relative_path)?;
    let (document, buffers, images) = gltf::import(&record.absolute_path).map_err(|error| {
        EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.composition.gltf.import".to_string(),
            reason: format!(
                "{} failed glTF import: {error}",
                record.absolute_path.display()
            ),
        }
    })?;
    let transform = Mat4::from_scale_rotation_translation(
        Vec3::splat(placement.scale),
        Quat::from_rotation_y(placement.yaw_degrees.to_radians()),
        Vec3::from_array(placement.translation),
    );
    let scene = document
        .default_scene()
        .or_else(|| document.scenes().next())
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.composition.gltf.scene".to_string(),
            reason: format!("{} has no scene", record.relative_path),
        })?;
    for node in scene.nodes() {
        append_node(
            node,
            transform,
            &buffers,
            &images,
            build,
            texture_atlas,
            &record.relative_path,
        )?;
    }

    Ok(CompositionStats {
        source_paths: validation.dependencies.into_iter().collect(),
        material_count: document.materials().count(),
        texture_count: document.textures().count(),
        image_count: images.len(),
    })
}

pub(super) fn add_ground(build: &mut CompositionBuild) -> Result<(), EngineError> {
    add_quad(
        build,
        Vec3::new(0.0, -0.04, 0.0),
        82.0,
        62.0,
        0.0,
        [0.34, 0.53, 0.33, 0.0],
        [0.0, 1.0, 0.0, 0.0],
    )
}

pub(super) fn add_path(build: &mut CompositionBuild) -> Result<(), EngineError> {
    for (center, yaw, length, width) in [
        (Vec3::new(-29.0, 0.0, -25.0), -32.0_f32, 30.0, 6.5),
        (Vec3::new(-9.0, 0.01, -12.0), -18.0, 26.0, 6.0),
        (Vec3::new(13.0, 0.02, 2.5), 24.0, 29.0, 6.5),
        (Vec3::new(34.0, 0.03, 17.0), 42.0, 25.0, 6.0),
    ] {
        add_quad(
            build,
            center,
            length,
            width,
            yaw,
            [0.55, 0.42, 0.27, 0.0],
            [0.0, 0.86, 0.0, 0.0],
        )?;
    }
    Ok(())
}

pub(super) fn add_selection_ring(build: &mut CompositionBuild) -> Result<(), EngineError> {
    let segments = 64_u32;
    let center = Vec3::new(5.0, 0.08, -2.0);
    for segment in 0..segments {
        let a0 = segment as f32 / segments as f32 * std::f32::consts::TAU;
        let a1 = (segment + 1) as f32 / segments as f32 * std::f32::consts::TAU;
        push_quad_vertices(
            build,
            [
                ring_point(center, 10.4, a0),
                ring_point(center, 11.2, a0),
                ring_point(center, 11.2, a1),
                ring_point(center, 10.4, a1),
            ],
            [1.0, 0.68, 0.2, 1.15],
            [0.0, 0.42, 0.0, 0.0],
        )?;
    }
    build.mesh_primitives += 1;
    Ok(())
}

pub(super) fn bounds(vertices: &[EditorWorldVertex]) -> Result<(Vec3, Vec3), EngineError> {
    let Some(first) = vertices.first() else {
        return invalid_composition("geometry", "composition has no renderable vertices");
    };
    let mut min = Vec3::from_array(first.position);
    let mut max = min;
    for vertex in vertices {
        let point = Vec3::from_array(vertex.position);
        if !point.is_finite() {
            return invalid_composition("bounds", "composition contains non-finite bounds");
        }
        min = min.min(point);
        max = max.max(point);
    }
    Ok((min, max))
}

fn append_node(
    node: gltf::Node<'_>,
    parent_transform: Mat4,
    buffers: &[gltf::buffer::Data],
    images: &[gltf::image::Data],
    build: &mut CompositionBuild,
    texture_atlas: &mut TextureAtlasBuilder,
    source_relative_path: &str,
) -> Result<(), EngineError> {
    let transform = parent_transform * Mat4::from_cols_array_2d(&node.transform().matrix());
    if let Some(mesh) = node.mesh() {
        for primitive in mesh.primitives() {
            append_primitive(
                primitive,
                transform,
                buffers,
                images,
                build,
                texture_atlas,
                source_relative_path,
            )?;
        }
    }
    for child in node.children() {
        append_node(
            child,
            transform,
            buffers,
            images,
            build,
            texture_atlas,
            source_relative_path,
        )?;
    }
    Ok(())
}

fn append_primitive(
    primitive: gltf::Primitive<'_>,
    transform: Mat4,
    buffers: &[gltf::buffer::Data],
    images: &[gltf::image::Data],
    build: &mut CompositionBuild,
    texture_atlas: &mut TextureAtlasBuilder,
    source_relative_path: &str,
) -> Result<(), EngineError> {
    if primitive.mode() != gltf::mesh::Mode::Triangles {
        return invalid_composition(
            "gltf.primitive.mode",
            format!(
                "{source_relative_path} uses unsupported mode {:?}",
                primitive.mode()
            ),
        );
    }
    let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));
    let positions = reader
        .read_positions()
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.composition.gltf.positions".to_string(),
            reason: format!("{source_relative_path} primitive is missing POSITION"),
        })?
        .collect::<Vec<_>>();
    if positions.is_empty() {
        return invalid_composition("gltf.positions", "POSITION accessor is empty");
    }
    let indices = match reader.read_indices() {
        Some(read) => read.into_u32().collect::<Vec<_>>(),
        None => {
            let count = checked_vertex_base(positions.len())?;
            (0..count).collect::<Vec<_>>()
        }
    };
    if indices.len() % 3 != 0 {
        return invalid_composition(
            "gltf.indices",
            format!("{source_relative_path} triangle index count is not divisible by 3"),
        );
    }
    let normals = reader.read_normals().map(|read| read.collect::<Vec<_>>());
    if let Some(normals) = &normals {
        require_same_len(
            normals.len(),
            positions.len(),
            "NORMAL",
            source_relative_path,
        )?;
    }
    let uvs = reader
        .read_tex_coords(0)
        .map(|read| read.into_f32().collect::<Vec<_>>())
        .unwrap_or_else(|| vec![[0.0, 0.0]; positions.len()]);
    require_same_len(
        uvs.len(),
        positions.len(),
        "TEXCOORD_0",
        source_relative_path,
    )?;
    let colors = reader
        .read_colors(0)
        .map(|read| read.into_rgba_f32().collect::<Vec<_>>());
    if let Some(colors) = &colors {
        require_same_len(
            colors.len(),
            positions.len(),
            "COLOR_0",
            source_relative_path,
        )?;
    }
    let material = primitive.material();
    let material_color = material_color(&material)?;
    let material_pbr = material_pbr(&material)?;
    let atlas_region =
        texture_atlas.region_for_material(&material, source_relative_path, images)?;

    for triangle in indices.chunks(3) {
        let world_points = [
            transform_point(transform, position_at(&positions, triangle[0])?)?,
            transform_point(transform, position_at(&positions, triangle[1])?)?,
            transform_point(transform, position_at(&positions, triangle[2])?)?,
        ];
        let flat_normal = flat_normal(world_points, source_relative_path)?;
        let base = checked_vertex_base(build.vertices.len())?;
        for (corner, index) in triangle.iter().copied().enumerate() {
            let normal = match &normals {
                Some(normals) => transform_normal(transform, normals[index as usize])?,
                None => flat_normal,
            };
            let vertex_color = colors
                .as_ref()
                .map(|colors| colors[index as usize])
                .unwrap_or([1.0, 1.0, 1.0, 1.0]);
            build.vertices.push(vertex(
                world_points[corner],
                normal,
                atlas_region.map_uv(uvs[index as usize]),
                multiply_color(material_color, vertex_color),
                material_pbr,
            )?);
        }
        build.indices.extend([base, base + 1, base + 2]);
    }
    build.mesh_primitives += 1;
    Ok(())
}

fn add_quad(
    build: &mut CompositionBuild,
    center: Vec3,
    half_length: f32,
    half_width: f32,
    yaw_degrees: f32,
    color: [f32; 4],
    pbr: [f32; 4],
) -> Result<(), EngineError> {
    let yaw = yaw_degrees.to_radians();
    let forward = Vec3::new(yaw.sin(), 0.0, yaw.cos());
    let side = Vec3::new(forward.z, 0.0, -forward.x);
    push_quad_vertices(
        build,
        [
            center - forward * half_length - side * half_width,
            center + forward * half_length - side * half_width,
            center + forward * half_length + side * half_width,
            center - forward * half_length + side * half_width,
        ],
        color,
        pbr,
    )?;
    build.mesh_primitives += 1;
    Ok(())
}

fn push_quad_vertices(
    build: &mut CompositionBuild,
    points: [Vec3; 4],
    color: [f32; 4],
    pbr: [f32; 4],
) -> Result<(), EngineError> {
    let base = checked_vertex_base(build.vertices.len())?;
    for (point, uv) in points
        .into_iter()
        .zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]])
    {
        build.vertices.push(vertex(point, Vec3::Y, uv, color, pbr)?);
    }
    build
        .indices
        .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    Ok(())
}

fn vertex(
    position: Vec3,
    normal: Vec3,
    uv: [f32; 2],
    color: [f32; 4],
    pbr: [f32; 4],
) -> Result<EditorWorldVertex, EngineError> {
    let normal = normal.normalize_or_zero();
    if !position.is_finite()
        || !normal.is_finite()
        || normal == Vec3::ZERO
        || !Vec2::from_array(uv).is_finite()
        || color.iter().any(|value| !value.is_finite())
        || pbr.iter().any(|value| !value.is_finite())
    {
        return invalid_composition("vertex", "composition vertex contains invalid data");
    }
    Ok(EditorWorldVertex::new(
        position.to_array(),
        normal.to_array(),
        orthogonal_tangent(normal)?,
        uv,
        color,
        pbr,
    ))
}

fn transform_point(transform: Mat4, position: [f32; 3]) -> Result<Vec3, EngineError> {
    let point = transform.transform_point3(Vec3::from_array(position));
    if !point.is_finite() {
        return invalid_composition("gltf.positions", "transformed POSITION is not finite");
    }
    Ok(point)
}

fn transform_normal(transform: Mat4, normal: [f32; 3]) -> Result<Vec3, EngineError> {
    let normal = transform
        .transform_vector3(Vec3::from_array(normal))
        .normalize_or_zero();
    if !normal.is_finite() || normal == Vec3::ZERO {
        return invalid_composition("gltf.normals", "transformed NORMAL is invalid");
    }
    Ok(normal)
}

fn flat_normal(points: [Vec3; 3], source_relative_path: &str) -> Result<Vec3, EngineError> {
    let normal = (points[1] - points[0])
        .cross(points[2] - points[0])
        .normalize_or_zero();
    if !normal.is_finite() || normal == Vec3::ZERO {
        return invalid_composition(
            "gltf.normals",
            format!("{source_relative_path} has a degenerate triangle"),
        );
    }
    Ok(normal)
}

fn position_at(positions: &[[f32; 3]], index: u32) -> Result<[f32; 3], EngineError> {
    positions
        .get(index as usize)
        .copied()
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_scene.composition.gltf.indices".to_string(),
            reason: format!("index {index} exceeds POSITION count"),
        })
}

fn material_color(material: &gltf::Material<'_>) -> Result<[f32; 4], EngineError> {
    let base = material.pbr_metallic_roughness().base_color_factor();
    let emissive = material
        .emissive_factor()
        .into_iter()
        .fold(0.0_f32, f32::max);
    let color = [base[0], base[1], base[2], emissive];
    if color.iter().any(|value| !value.is_finite()) {
        return invalid_composition("gltf.material", "material color factor is not finite");
    }
    Ok(color)
}

fn material_pbr(material: &gltf::Material<'_>) -> Result<[f32; 4], EngineError> {
    let pbr = material.pbr_metallic_roughness();
    let alpha_cutoff = match material.alpha_mode() {
        gltf::material::AlphaMode::Mask => material.alpha_cutoff().unwrap_or(0.5),
        _ => 0.0,
    };
    let values = [
        pbr.metallic_factor(),
        pbr.roughness_factor(),
        0.0,
        alpha_cutoff,
    ];
    if values.iter().any(|value| !value.is_finite()) {
        return invalid_composition("gltf.material", "material PBR factor is not finite");
    }
    Ok(values)
}

fn multiply_color(material_color: [f32; 4], vertex_color: [f32; 4]) -> [f32; 4] {
    [
        material_color[0] * vertex_color[0],
        material_color[1] * vertex_color[1],
        material_color[2] * vertex_color[2],
        material_color[3],
    ]
}

fn ring_point(center: Vec3, radius: f32, angle: f32) -> Vec3 {
    center + Vec3::new(angle.cos() * radius, 0.0, angle.sin() * radius)
}

fn orthogonal_tangent(normal: Vec3) -> Result<[f32; 4], EngineError> {
    let reference = if normal.y.abs() < 0.9 {
        Vec3::Y
    } else {
        Vec3::X
    };
    let tangent = reference.cross(normal).normalize_or_zero();
    if !tangent.is_finite() || tangent == Vec3::ZERO {
        return invalid_composition("tangent", "failed to derive tangent from normal");
    }
    Ok(tangent.extend(1.0).to_array())
}

fn require_same_len(
    actual: usize,
    expected: usize,
    attribute: &'static str,
    source_relative_path: &str,
) -> Result<(), EngineError> {
    if actual != expected {
        return invalid_composition(
            "gltf.attribute_count",
            format!(
                "{source_relative_path} {attribute} count {actual} != POSITION count {expected}"
            ),
        );
    }
    Ok(())
}

fn checked_vertex_base(len: usize) -> Result<u32, EngineError> {
    u32::try_from(len).map_err(|_| EngineError::UiRenderInvalidConfig {
        field: "editor.asset_scene.composition.vertex_count".to_string(),
        reason: "composition exceeds u32 index space".to_string(),
    })
}
