use litd_hash::sha256_hex;
use std::path::Path;

use litd_engine::{
    EngineError,
    calyx_json_store::{read_calyx_json_bytes, write_calyx_json_bytes},
    render::{
        shader::ShaderSystemSettings,
        stylized::{StylizedGallerySelection, build_stylized_shader_library},
    },
};
use serde::{Deserialize, Serialize};

use super::{
    RenderAnimationBinding, RenderLightingPlan, RenderMaterialBinding, RenderSceneComposition,
    validate_animation_binding, validate_lighting_plan, validate_material_binding,
    validate_scene_composition,
};

#[path = "mcp_render_tools_store_helpers.rs"]
mod mcp_render_tools_store_helpers;

use mcp_render_tools_store_helpers::{
    render_ledger_spec, render_state_spec, store_error, validate_path, validate_single_line,
};

pub const MCP_RENDER_STATE_SCHEMA: &str = "litd.mcp.render_tools.state.v1";
pub const MCP_RENDER_LEDGER_SCHEMA: &str = "litd.mcp.render_tools.ledger.v1";
const MCP_RENDER_VAULT_ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5FC8";
const MCP_RENDER_VAULT_PURPOSE: &[u8] = b"litd-mcp-render-tools-issue1363";
const MCP_RENDER_COLLECTION: &str = "litd_mcp_render_tools";
const MCP_RENDER_STATE_ROW: &[u8] = b"render/state/latest";
const MCP_RENDER_LEDGER_ROW: &[u8] = b"render/ledger/latest";
const MCP_RENDER_STATE_COLUMN: &[u8] = b"state_json";
const MCP_RENDER_LEDGER_COLUMN: &[u8] = b"ledger_json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpRenderState {
    pub schema: String,
    pub issue: u32,
    pub state_id: String,
    pub source_of_truth: String,
    pub update_count: u64,
    pub materials: Vec<RenderMaterialBinding>,
    pub lighting: Option<RenderLightingPlan>,
    pub animation: Option<RenderAnimationBinding>,
    pub post_process: Option<litd_engine::render::post::PostProcessSettings>,
    pub scene: Option<RenderSceneComposition>,
    #[serde(default)]
    pub shader_gallery: Option<StylizedGallerySelection>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpRenderStateReadback {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub state: McpRenderState,
    pub material_count: usize,
    pub light_count: usize,
    pub animation_clip_count: usize,
    pub scene_layer_count: usize,
    pub scene_placement_count: usize,
    pub material_assignment_count: usize,
    pub shader_gallery_material_count: usize,
    pub shader_gallery_selected_preset: Option<String>,
    pub shader_gallery_custom_wgsl_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpRenderToolLedger {
    pub schema: String,
    pub issue: u32,
    pub ledger_id: String,
    pub source_of_truth: String,
    pub record_count: usize,
    pub records: Vec<McpRenderToolRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpRenderToolRecord {
    pub request_id: String,
    pub requested_by: String,
    pub tool_name: String,
    pub operation_id: String,
    pub state_path: String,
    pub state_sha256: String,
    pub state_bytes: u64,
    pub state_update_count: u64,
    pub action_summary: String,
    pub affected_material_ids: Vec<String>,
    pub light_count: usize,
    pub animation_clip_count: usize,
    pub scene_id: Option<String>,
    pub scene_placement_count: usize,
    pub post_pass_count: Option<usize>,
    #[serde(default)]
    pub shader_gallery_selected_preset: Option<String>,
    #[serde(default)]
    pub shader_gallery_material_count: usize,
    #[serde(default)]
    pub custom_wgsl_shader_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpRenderToolLedgerReadback {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub ledger: McpRenderToolLedger,
}

impl McpRenderState {
    pub fn new(state_id: impl Into<String>) -> Result<Self, EngineError> {
        let state = Self {
            schema: MCP_RENDER_STATE_SCHEMA.to_string(),
            issue: 923,
            state_id: state_id.into(),
            source_of_truth: "Calyx Aster MCP render state row over Rust/wgpu inputs".to_string(),
            update_count: 0,
            materials: Vec::new(),
            lighting: None,
            animation: None,
            post_process: None,
            scene: None,
            shader_gallery: None,
        };
        validate_state_identity(&state)?;
        Ok(state)
    }

    pub fn upsert_material(&mut self, binding: RenderMaterialBinding) -> Result<(), EngineError> {
        validate_material_binding(&binding)?;
        if let Some(existing) = self
            .materials
            .iter_mut()
            .find(|existing| existing.material_id == binding.material_id)
        {
            *existing = binding;
        } else {
            self.materials.push(binding);
        }
        self.materials
            .sort_by(|left, right| left.material_id.cmp(&right.material_id));
        self.update_count += 1;
        Ok(())
    }

    pub fn set_lighting_animation_post(
        &mut self,
        lighting: RenderLightingPlan,
        animation: RenderAnimationBinding,
        post_process: litd_engine::render::post::PostProcessSettings,
    ) {
        self.lighting = Some(lighting);
        self.animation = Some(animation);
        self.post_process = Some(post_process);
        self.update_count += 1;
    }

    pub fn set_scene_composition(&mut self, scene: RenderSceneComposition) {
        self.scene = Some(scene);
        self.update_count += 1;
    }

    pub fn set_shader_gallery(&mut self, gallery: StylizedGallerySelection) {
        self.shader_gallery = Some(gallery);
        self.update_count += 1;
    }
}

pub fn load_or_create_mcp_render_state(
    path: impl AsRef<Path>,
    state_id: impl Into<String>,
) -> Result<McpRenderState, EngineError> {
    let path = path.as_ref();
    validate_path("state_path", path)?;
    let state_id = state_id.into();
    validate_single_line("state_id", &state_id)?;
    if path.exists() {
        let state = read_mcp_render_state(path)?.state;
        if state.state_id != state_id {
            return Err(store_error(
                "state_id",
                format!(
                    "{} contains state_id={} but request specified {state_id}",
                    path.display(),
                    state.state_id
                ),
            ));
        }
        Ok(state)
    } else {
        McpRenderState::new(state_id)
    }
}

pub fn write_mcp_render_state(
    path: impl AsRef<Path>,
    state: &McpRenderState,
) -> Result<McpRenderStateReadback, EngineError> {
    validate_mcp_render_state(state)?;
    let path = path.as_ref();
    validate_path("state_path", path)?;
    let bytes =
        serde_json::to_vec_pretty(state).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-render-state-json",
            reason: format!("serialize render MCP state: {error}"),
        })?;
    let stored = write_calyx_json_bytes(&render_state_spec(path), &bytes)
        .map_err(|error| store_error("state.write", error))?;
    if stored.bytes != bytes {
        return Err(store_error(
            "state.write",
            "Aster render state bytes did not match serialized bytes",
        ));
    }
    let readback = read_mcp_render_state(path)?;
    if readback.state != *state {
        return Err(store_error(
            "state.readback",
            format!("{} readback did not match written state", path.display()),
        ));
    }
    Ok(readback)
}

pub fn read_mcp_render_state(
    path: impl AsRef<Path>,
) -> Result<McpRenderStateReadback, EngineError> {
    let path = path.as_ref();
    validate_path("state_path", path)?;
    let readback = read_calyx_json_bytes(&render_state_spec(path))
        .map_err(|error| store_error("state.read", error))?
        .ok_or_else(|| {
            store_error(
                "state.read",
                format!("missing Calyx Aster render state row at {}", path.display()),
            )
        })?;
    let bytes = readback.bytes;
    let state: McpRenderState =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-render-state-json",
            reason: format!("parse render MCP state {}: {error}", path.display()),
        })?;
    validate_mcp_render_state(&state)?;
    Ok(McpRenderStateReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        material_count: state.materials.len(),
        light_count: state
            .lighting
            .as_ref()
            .map(|plan| plan.lights.len())
            .unwrap_or(0),
        animation_clip_count: state
            .animation
            .as_ref()
            .map(|animation| animation.clips.len())
            .unwrap_or(0),
        scene_layer_count: state
            .scene
            .as_ref()
            .map(|scene| scene.layers.len())
            .unwrap_or(0),
        scene_placement_count: state
            .scene
            .as_ref()
            .map(|scene| scene.placements.len())
            .unwrap_or(0),
        material_assignment_count: state
            .scene
            .as_ref()
            .map(|scene| scene.material_assignments.len())
            .unwrap_or(0),
        shader_gallery_material_count: state
            .shader_gallery
            .as_ref()
            .map(|gallery| gallery.materials.len())
            .unwrap_or(0),
        shader_gallery_selected_preset: state
            .shader_gallery
            .as_ref()
            .map(|gallery| gallery.selected_preset.id().to_string()),
        shader_gallery_custom_wgsl_id: state
            .shader_gallery
            .as_ref()
            .and_then(|gallery| gallery.custom_wgsl.as_ref())
            .map(|custom| custom.shader_id.clone()),
        state,
    })
}

pub fn write_mcp_render_tool_ledger(
    path: impl AsRef<Path>,
    ledger_id: impl Into<String>,
    record: McpRenderToolRecord,
) -> Result<McpRenderToolLedgerReadback, EngineError> {
    let ledger = build_mcp_render_tool_ledger(ledger_id, vec![record])?;
    validate_mcp_render_tool_ledger(&ledger)?;
    let path = path.as_ref();
    validate_path("ledger_path", path)?;
    let bytes =
        serde_json::to_vec_pretty(&ledger).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-render-ledger-json",
            reason: format!("serialize render MCP ledger: {error}"),
        })?;
    let stored = write_calyx_json_bytes(&render_ledger_spec(path), &bytes)
        .map_err(|error| store_error("ledger.write", error))?;
    if stored.bytes != bytes {
        return Err(store_error(
            "ledger.write",
            "Aster render ledger bytes did not match serialized bytes",
        ));
    }
    let readback = read_mcp_render_tool_ledger(path)?;
    if readback.ledger != ledger {
        return Err(store_error(
            "ledger.readback",
            format!("{} readback did not match written ledger", path.display()),
        ));
    }
    Ok(readback)
}

pub fn read_mcp_render_tool_ledger(
    path: impl AsRef<Path>,
) -> Result<McpRenderToolLedgerReadback, EngineError> {
    let path = path.as_ref();
    validate_path("ledger_path", path)?;
    let readback = read_calyx_json_bytes(&render_ledger_spec(path))
        .map_err(|error| store_error("ledger.read", error))?
        .ok_or_else(|| {
            store_error(
                "ledger.read",
                format!(
                    "missing Calyx Aster render ledger row at {}",
                    path.display()
                ),
            )
        })?;
    let bytes = readback.bytes;
    let ledger: McpRenderToolLedger =
        serde_json::from_slice(&bytes).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-render-ledger-json",
            reason: format!("parse render MCP ledger {}: {error}", path.display()),
        })?;
    validate_mcp_render_tool_ledger(&ledger)?;
    Ok(McpRenderToolLedgerReadback {
        path: path.display().to_string(),
        bytes: bytes.len() as u64,
        sha256: sha256_hex(&bytes),
        ledger,
    })
}

pub fn validate_mcp_render_state(state: &McpRenderState) -> Result<(), EngineError> {
    validate_state_identity(state)?;
    if state.update_count == 0
        && (state.materials.is_empty()
            || state.lighting.is_some()
            || state.animation.is_some()
            || state.post_process.is_some()
            || state.scene.is_some())
    {
        return Err(store_error(
            "state.update_count",
            "new states must be empty until the first verified mutation",
        ));
    }
    for material in &state.materials {
        validate_material_binding(material)?;
    }
    if let Some(lighting) = &state.lighting {
        validate_lighting_plan(lighting)?;
    }
    if let Some(animation) = &state.animation {
        validate_animation_binding(animation)?;
    }
    if let Some(post) = state.post_process {
        post.validate()?;
    }
    if let Some(scene) = &state.scene {
        validate_scene_composition(scene, state)?;
    }
    if let Some(gallery) = &state.shader_gallery {
        let library = build_stylized_shader_library(ShaderSystemSettings::default())?;
        litd_engine::render::stylized::build_stylized_gallery_readback(
            ShaderSystemSettings::default(),
            &library,
            gallery,
        )?;
    }
    Ok(())
}

pub fn validate_mcp_render_tool_ledger(ledger: &McpRenderToolLedger) -> Result<(), EngineError> {
    validate_single_line("ledger_id", &ledger.ledger_id)?;
    if ledger.schema != MCP_RENDER_LEDGER_SCHEMA
        || ledger.issue != 923
        || ledger.record_count == 0
        || ledger.record_count != ledger.records.len()
    {
        return Err(store_error(
            "ledger",
            "schema, issue, and record count are invalid",
        ));
    }
    for record in &ledger.records {
        validate_record(record)?;
    }
    Ok(())
}

fn build_mcp_render_tool_ledger(
    ledger_id: impl Into<String>,
    records: Vec<McpRenderToolRecord>,
) -> Result<McpRenderToolLedger, EngineError> {
    let ledger = McpRenderToolLedger {
        schema: MCP_RENDER_LEDGER_SCHEMA.to_string(),
        issue: 923,
        ledger_id: ledger_id.into(),
        source_of_truth: "Calyx Aster MCP render tool ledger row + render state row".to_string(),
        record_count: records.len(),
        records,
    };
    validate_mcp_render_tool_ledger(&ledger)?;
    Ok(ledger)
}

fn validate_state_identity(state: &McpRenderState) -> Result<(), EngineError> {
    validate_single_line("state_id", &state.state_id)?;
    if state.schema != MCP_RENDER_STATE_SCHEMA
        || state.issue != 923
        || state.source_of_truth.trim().is_empty()
    {
        return Err(store_error(
            "state",
            "schema, issue, and source_of_truth are invalid",
        ));
    }
    Ok(())
}

fn validate_record(record: &McpRenderToolRecord) -> Result<(), EngineError> {
    validate_single_line("record.request_id", &record.request_id)?;
    validate_single_line("record.requested_by", &record.requested_by)?;
    validate_single_line("record.state_path", &record.state_path)?;
    validate_single_line("record.action_summary", &record.action_summary)?;
    if !record.tool_name.starts_with("litd.engine.render.")
        || !record.operation_id.starts_with("engine.render.")
        || record.state_sha256.len() != 64
        || record.state_bytes == 0
        || record.state_update_count == 0
    {
        return Err(store_error(
            "record",
            "tool, state hash, bytes, and update count must be concrete",
        ));
    }
    for material_id in &record.affected_material_ids {
        validate_single_line("record.affected_material_id", material_id)?;
    }
    if let Some(scene_id) = &record.scene_id {
        validate_single_line("record.scene_id", scene_id)?;
    }
    if let Some(preset) = &record.shader_gallery_selected_preset {
        validate_single_line("record.shader_gallery_selected_preset", preset)?;
    }
    if let Some(shader_id) = &record.custom_wgsl_shader_id {
        validate_single_line("record.custom_wgsl_shader_id", shader_id)?;
    }
    Ok(())
}
