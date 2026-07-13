//! Minimal, dependency-free binary glTF (`.glb`) writer for the mesh-generation stage (#790).
//!
//! The engine already depends on the `gltf` crate to *read* GLB, but not to write it. Writing GLB
//! is straightforward: a 12-byte header followed by a JSON chunk (the glTF document) and a BIN
//! chunk (the packed vertex/index buffer). Emitting it directly keeps the pipeline dependency-free
//! and, crucially, lets an FSV read the produced bytes back with the *independent* `gltf` importer
//! — a different code path than the writer, so a round-trip actually proves validity (#800).
//!
//! Layout of the single BIN buffer (all little-endian, each block 4-byte aligned):
//! `[positions: vec3<f32>][normals: vec3<f32>][uvs: vec2<f32>][indices: u32]`.

use serde_json::json;

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"
const COMPONENT_FLOAT: u32 = 5126;
const COMPONENT_U32: u32 = 5125;
const TARGET_ARRAY_BUFFER: u32 = 34962;
const TARGET_ELEMENT_ARRAY_BUFFER: u32 = 34963;

/// Write a triangle mesh to GLB bytes. `positions`/`normals` are `vec3`, `uvs` are `vec2`, and
/// `indices` reference vertices. Fails loud on empty geometry or mismatched attribute lengths.
pub fn write_glb(
    mesh_name: &str,
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
) -> Result<Vec<u8>, String> {
    let vertex_count = positions.len();
    if vertex_count == 0 {
        return Err("glb write: mesh has no vertices".to_string());
    }
    if indices.is_empty() {
        return Err("glb write: mesh has no indices".to_string());
    }
    if normals.len() != vertex_count || uvs.len() != vertex_count {
        return Err(format!(
            "glb write: attribute length mismatch (positions {vertex_count}, normals {}, uvs {})",
            normals.len(),
            uvs.len()
        ));
    }
    if indices.len() % 3 != 0 {
        return Err(format!(
            "glb write: index count {} is not a multiple of 3",
            indices.len()
        ));
    }
    if let Some(&max) = indices.iter().max() {
        if max as usize >= vertex_count {
            return Err(format!(
                "glb write: index {max} out of range for {vertex_count} vertices"
            ));
        }
    }

    // Pack the BIN buffer.
    let mut bin = Vec::new();
    let positions_offset = bin.len();
    for p in positions {
        for c in p {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let normals_offset = bin.len();
    for n in normals {
        for c in n {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let uvs_offset = bin.len();
    for uv in uvs {
        for c in uv {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let indices_offset = bin.len();
    for &i in indices {
        bin.extend_from_slice(&i.to_le_bytes());
    }

    let (pos_min, pos_max) = position_bounds(positions);

    let document = json!({
        "asset": { "version": "2.0", "generator": "litd.asset_gen.glb_writer.v1" },
        "scene": 0,
        "scenes": [ { "nodes": [0] } ],
        "nodes": [ { "mesh": 0, "name": mesh_name } ],
        "meshes": [ {
            "name": mesh_name,
            "primitives": [ {
                "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
                "indices": 3,
                "mode": 4
            } ]
        } ],
        "buffers": [ { "byteLength": bin.len() } ],
        "bufferViews": [
            { "buffer": 0, "byteOffset": positions_offset, "byteLength": vertex_count * 12, "target": TARGET_ARRAY_BUFFER },
            { "buffer": 0, "byteOffset": normals_offset, "byteLength": vertex_count * 12, "target": TARGET_ARRAY_BUFFER },
            { "buffer": 0, "byteOffset": uvs_offset, "byteLength": vertex_count * 8, "target": TARGET_ARRAY_BUFFER },
            { "buffer": 0, "byteOffset": indices_offset, "byteLength": indices.len() * 4, "target": TARGET_ELEMENT_ARRAY_BUFFER }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": COMPONENT_FLOAT, "count": vertex_count, "type": "VEC3", "min": pos_min, "max": pos_max },
            { "bufferView": 1, "componentType": COMPONENT_FLOAT, "count": vertex_count, "type": "VEC3" },
            { "bufferView": 2, "componentType": COMPONENT_FLOAT, "count": vertex_count, "type": "VEC2" },
            { "bufferView": 3, "componentType": COMPONENT_U32, "count": indices.len(), "type": "SCALAR" }
        ]
    });

    let mut json_bytes = serde_json::to_vec(&document).map_err(|err| format!("glb json: {err}"))?;
    pad_to_4(&mut json_bytes, 0x20); // pad JSON chunk with spaces
    let mut bin_bytes = bin;
    pad_to_4(&mut bin_bytes, 0x00); // pad BIN chunk with zeros

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin_bytes.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(&GLB_MAGIC.to_le_bytes());
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());

    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&CHUNK_JSON.to_le_bytes());
    glb.extend_from_slice(&json_bytes);

    glb.extend_from_slice(&(bin_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&CHUNK_BIN.to_le_bytes());
    glb.extend_from_slice(&bin_bytes);

    Ok(glb)
}

/// Summary of a GLB parsed by the independent `gltf` importer (a different code path than
/// [`write_glb`]). Used by FSV harnesses and the mesh QA path to prove a written GLB actually
/// round-trips through a conformant reader.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GlbValidation {
    pub mesh_count: usize,
    pub primitive_count: usize,
    pub position_accessors: usize,
    pub index_count: usize,
}

/// Import GLB bytes with the `gltf` crate and summarise the geometry. Fails loud if the bytes are
/// not a valid GLB or carry no positioned primitive.
pub fn validate_glb(bytes: &[u8]) -> Result<GlbValidation, String> {
    let (document, _buffers, _images) =
        ::gltf::import_slice(bytes).map_err(|err| format!("gltf import failed: {err}"))?;
    let mut primitive_count = 0usize;
    let mut position_accessors = 0usize;
    let mut index_count = 0usize;
    for mesh in document.meshes() {
        for primitive in mesh.primitives() {
            primitive_count += 1;
            if primitive.get(&::gltf::Semantic::Positions).is_some() {
                position_accessors += 1;
            }
            if let Some(indices) = primitive.indices() {
                index_count += indices.count();
            }
        }
    }
    if primitive_count == 0 {
        return Err("gltf import produced no primitives".to_string());
    }
    if position_accessors == 0 {
        return Err("gltf import produced no POSITION accessor".to_string());
    }
    Ok(GlbValidation {
        mesh_count: document.meshes().count(),
        primitive_count,
        position_accessors,
        index_count,
    })
}

fn position_bounds(positions: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for p in positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    (min, max)
}

fn pad_to_4(bytes: &mut Vec<u8>, fill: u8) {
    while bytes.len() % 4 != 0 {
        bytes.push(fill);
    }
}
