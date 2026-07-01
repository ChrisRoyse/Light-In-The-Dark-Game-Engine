use std::{fs, path::Path};

use litd_engine::EngineError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    RenderAnimationBinding, RenderLightingPlan, RenderMaterialBinding, RenderSceneComposition,
    validate_animation_binding, validate_lighting_plan, validate_material_binding,
    validate_scene_composition,
};

pub const MCP_RENDER_STATE_SCHEMA: &str = "litd.mcp.render_tools.state.v1";
pub const MCP_RENDER_LEDGER_SCHEMA: &str = "litd.mcp.render_tools.ledger.v1";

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
            source_of_truth: "MCP render state JSON over Rust/wgpu renderer inputs".to_string(),
            update_count: 0,
            materials: Vec::new(),
            lighting: None,
            animation: None,
            post_process: None,
            scene: None,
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
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            store_error(
                "state.parent",
                format!("failed to create {}: {error}", parent.display()),
            )
        })?;
    }
    let bytes =
        serde_json::to_vec_pretty(state).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-render-state-json",
            reason: format!("serialize render MCP state: {error}"),
        })?;
    fs::write(path, &bytes).map_err(|error| {
        store_error(
            "state.write",
            format!("failed to write {}: {error}", path.display()),
        )
    })?;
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
    let bytes = fs::read(path).map_err(|error| {
        store_error(
            "state.read",
            format!("failed to read {}: {error}", path.display()),
        )
    })?;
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
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            store_error(
                "ledger.parent",
                format!("failed to create {}: {error}", parent.display()),
            )
        })?;
    }
    let bytes =
        serde_json::to_vec_pretty(&ledger).map_err(|error| EngineError::SerializationFailed {
            format: "mcp-render-ledger-json",
            reason: format!("serialize render MCP ledger: {error}"),
        })?;
    fs::write(path, &bytes).map_err(|error| {
        store_error(
            "ledger.write",
            format!("failed to write {}: {error}", path.display()),
        )
    })?;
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
    let bytes = fs::read(path).map_err(|error| {
        store_error(
            "ledger.read",
            format!("failed to read {}: {error}", path.display()),
        )
    })?;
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
        source_of_truth: "MCP render tool ledger JSON + MCP render state JSON".to_string(),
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
    Ok(())
}

fn validate_single_line(field: &str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty() || value.contains(['\n', '\r', '\t']) {
        return Err(store_error(
            field,
            "value must be non-empty single-line text",
        ));
    }
    Ok(())
}

fn validate_path(field: &str, path: &Path) -> Result<(), EngineError> {
    if path.as_os_str().is_empty() {
        return Err(store_error(field, "path must be non-empty"));
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn store_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    let field = format!("editor.mcp_render_tools.store.{}", field.into());
    let reason = reason.into();
    tracing::error!(
        target: "litd_editor::mcp_render_tools::store",
        field = %field,
        reason = %reason,
        "invalid render MCP state or ledger"
    );
    EngineError::UiRenderInvalidConfig { field, reason }
}
