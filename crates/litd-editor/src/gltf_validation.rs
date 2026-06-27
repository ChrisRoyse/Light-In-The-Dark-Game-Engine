use std::{
    collections::BTreeSet,
    fs,
    path::{Component, Path},
};

use litd_engine::EngineError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GltfValidationReport {
    pub mesh_count: usize,
    pub primitive_count: usize,
    pub vertex_count: usize,
    pub index_count: usize,
    pub buffer_count: usize,
    pub image_count: usize,
    pub dependencies: Vec<String>,
}

pub fn validate_gltf_source(
    source_absolute_path: &Path,
    source_relative_path: &str,
) -> Result<GltfValidationReport, EngineError> {
    let extension = source_absolute_path
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase());
    if !matches!(extension.as_deref(), Some("gltf" | "glb")) {
        return invalid_gltf("source.extension", "expected .gltf or .glb source");
    }
    let preflight = gltf::Gltf::open(source_absolute_path).map_err(|error| {
        EngineError::UiRenderInvalidConfig {
            field: "editor.asset_product.gltf.parse".to_string(),
            reason: format!(
                "{} failed glTF metadata parse: {error}",
                source_absolute_path.display()
            ),
        }
    })?;
    let required_extensions = preflight.document.extensions_required().collect::<Vec<_>>();
    if !required_extensions.is_empty() {
        return invalid_gltf(
            "extensions_required",
            format!(
                "core glTF importer rejects required extensions: {}",
                required_extensions.join("|")
            ),
        );
    }
    let dependencies = collect_dependencies(
        &preflight.document,
        source_absolute_path,
        source_relative_path,
    )?;
    let (document, buffers, images) =
        gltf::import(source_absolute_path).map_err(|error| EngineError::UiRenderInvalidConfig {
            field: "editor.asset_product.gltf.import".to_string(),
            reason: format!(
                "{} failed glTF import: {error}",
                source_absolute_path.display()
            ),
        })?;
    let mut primitive_count = 0;
    let mut vertex_count = 0;
    let mut index_count = 0;
    for mesh in document.meshes() {
        for primitive in mesh.primitives() {
            primitive_count += 1;
            let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));
            let positions =
                reader
                    .read_positions()
                    .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                        field: "editor.asset_product.gltf.positions".to_string(),
                        reason: format!("primitive {primitive_count} is missing POSITION data"),
                    })?;
            let vertices = positions.count();
            if vertices == 0 {
                return invalid_gltf("positions", "POSITION accessor is empty");
            }
            vertex_count += vertices;
            index_count += reader
                .read_indices()
                .map(|indices| indices.into_u32().count())
                .unwrap_or(vertices);
        }
    }
    let mesh_count = document.meshes().count();
    if mesh_count == 0 || primitive_count == 0 {
        return invalid_gltf(
            "geometry",
            "glTF source must contain at least one mesh primitive",
        );
    }
    if document.scenes().count() == 0 {
        return invalid_gltf("scenes", "glTF source must contain at least one scene");
    }
    Ok(GltfValidationReport {
        mesh_count,
        primitive_count,
        vertex_count,
        index_count,
        buffer_count: buffers.len(),
        image_count: images.len(),
        dependencies,
    })
}

fn collect_dependencies(
    document: &gltf::Document,
    source_absolute_path: &Path,
    source_relative_path: &str,
) -> Result<Vec<String>, EngineError> {
    let source_parent =
        source_absolute_path
            .parent()
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.asset_product.gltf.source_parent".to_string(),
                reason: format!(
                    "source path has no parent: {}",
                    source_absolute_path.display()
                ),
            })?;
    let relative_parent = Path::new(source_relative_path).parent().ok_or_else(|| {
        EngineError::UiRenderInvalidConfig {
            field: "editor.asset_product.gltf.relative_parent".to_string(),
            reason: format!("relative path has no parent: {source_relative_path}"),
        }
    })?;
    let mut dependencies = BTreeSet::new();
    for buffer in document.buffers() {
        if let gltf::buffer::Source::Uri(uri) = buffer.source() {
            push_dependency(uri, source_parent, relative_parent, &mut dependencies)?;
        }
    }
    for image in document.images() {
        if let gltf::image::Source::Uri { uri, .. } = image.source() {
            push_dependency(uri, source_parent, relative_parent, &mut dependencies)?;
        }
    }
    Ok(dependencies.into_iter().collect())
}

fn push_dependency(
    uri: &str,
    source_parent: &Path,
    relative_parent: &Path,
    dependencies: &mut BTreeSet<String>,
) -> Result<(), EngineError> {
    if uri.starts_with("data:") {
        return Ok(());
    }
    if uri.contains(':') {
        return invalid_gltf(
            "dependency.uri",
            format!("external URI is not local: {uri}"),
        );
    }
    let decoded = percent_decode_uri(uri)?;
    let dependency_path = Path::new(&decoded);
    reject_escaping_path(dependency_path, "dependency.uri")?;
    let absolute = source_parent.join(dependency_path);
    let metadata = fs::metadata(&absolute).map_err(|error| EngineError::UiRenderInvalidConfig {
        field: "editor.asset_product.gltf.dependency.exists".to_string(),
        reason: format!(
            "failed to inspect dependency {}: {error}",
            absolute.display()
        ),
    })?;
    if !metadata.is_file() {
        return invalid_gltf(
            "dependency.kind",
            format!("dependency is not a file: {}", absolute.display()),
        );
    }
    let relative = relative_parent.join(dependency_path);
    reject_escaping_path(&relative, "dependency.relative")?;
    dependencies.insert(path_to_forward_slashes(&relative));
    Ok(())
}

fn reject_escaping_path(path: &Path, field: &'static str) -> Result<(), EngineError> {
    if path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, Component::ParentDir | Component::Prefix(_)))
    {
        return invalid_gltf(
            field,
            format!("path escapes asset directory: {}", path.display()),
        );
    }
    Ok(())
}

fn percent_decode_uri(uri: &str) -> Result<String, EngineError> {
    let mut bytes = Vec::with_capacity(uri.len());
    let mut iter = uri.as_bytes().iter().copied();
    while let Some(byte) = iter.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let Some(high) = iter.next() else {
            return invalid_gltf("dependency.uri", format!("invalid percent escape in {uri}"));
        };
        let Some(low) = iter.next() else {
            return invalid_gltf("dependency.uri", format!("invalid percent escape in {uri}"));
        };
        let Some(decoded) = hex_pair(high, low) else {
            return invalid_gltf("dependency.uri", format!("invalid percent escape in {uri}"));
        };
        bytes.push(decoded);
    }
    String::from_utf8(bytes).map_err(|error| EngineError::UiRenderInvalidConfig {
        field: "editor.asset_product.gltf.dependency.uri".to_string(),
        reason: format!("dependency URI is not UTF-8: {error}"),
    })
}

fn hex_pair(high: u8, low: u8) -> Option<u8> {
    Some(hex_value(high)? * 16 + hex_value(low)?)
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn path_to_forward_slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn invalid_gltf<T>(field: impl Into<String>, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(EngineError::UiRenderInvalidConfig {
        field: format!("editor.asset_product.gltf.{}", field.into()),
        reason: reason.into(),
    })
}

#[cfg(test)]
#[path = "gltf_validation_tests.rs"]
mod tests;
