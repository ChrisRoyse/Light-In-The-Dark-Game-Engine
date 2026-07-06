//! Real render MCP tool dispatch over the shared Rust/wgpu render capability layer.

use std::path::{Path, PathBuf};

use litd_engine::{
    EngineError,
    math::Vec3,
    render::{
        lighting::{AmbientLight, ClusterGrid, RenderLight},
        material::PbrMaterial,
        post::{PostProcessSettings, build_post_process_plan},
    },
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::mcp_tools::{McpDomainTool, default_mcp_domain_toolset_manifest};

use self::mcp_render_tools_store::{
    McpRenderToolLedgerReadback, McpRenderToolRecord, load_or_create_mcp_render_state,
    write_mcp_render_state, write_mcp_render_tool_ledger,
};

#[path = "mcp_render_tools_shader_gallery.rs"]
mod mcp_render_tools_shader_gallery;
#[path = "mcp_render_tools_store.rs"]
mod mcp_render_tools_store;
#[path = "mcp_render_tools_validation.rs"]
mod mcp_render_tools_validation;

use mcp_render_tools_shader_gallery::set_shader_gallery;
pub use mcp_render_tools_shader_gallery::{SET_SHADER_GALLERY_TOOL, SetShaderGalleryArgs};
pub use mcp_render_tools_store::{
    MCP_RENDER_LEDGER_SCHEMA, MCP_RENDER_STATE_SCHEMA, McpRenderState, McpRenderStateReadback,
    McpRenderToolLedger, read_mcp_render_state, read_mcp_render_tool_ledger,
    validate_mcp_render_state, validate_mcp_render_tool_ledger,
};
pub use mcp_render_tools_validation::sample_issue923_material;
use mcp_render_tools_validation::{
    validate_animation_binding, validate_lighting_plan, validate_material_binding,
    validate_scene_composition, validate_single_line,
};

pub const SET_PBR_MATERIAL_TOOL: &str = "litd.engine.render.set_pbr_material";
pub const SET_LIGHTING_ANIMATION_POST_TOOL: &str = "litd.engine.render.set_lighting_animation_post";
pub const COMPOSE_SCENE_TOOL: &str = "litd.engine.render.compose_scene";
pub const READ_RENDER_TOOL: &str = "litd.engine.render.read_render";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpRenderToolCallOutput {
    pub tool_name: String,
    pub operation_id: String,
    pub source_of_truth: String,
    pub result: Value,
    pub state_readback: Option<McpRenderStateReadback>,
    pub ledger_readback: Option<McpRenderToolLedgerReadback>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetPbrMaterialArgs {
    pub state_path: PathBuf,
    pub state_id: String,
    pub ledger_path: PathBuf,
    pub ledger_id: String,
    pub request_id: String,
    pub requested_by: String,
    pub binding: RenderMaterialBinding,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetLightingAnimationPostArgs {
    pub state_path: PathBuf,
    pub state_id: String,
    pub ledger_path: PathBuf,
    pub ledger_id: String,
    pub request_id: String,
    pub requested_by: String,
    pub lighting: RenderLightingPlan,
    pub animation: RenderAnimationBinding,
    pub post_process: PostProcessSettings,
    pub viewport_width: u32,
    pub viewport_height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComposeSceneArgs {
    pub state_path: PathBuf,
    pub state_id: String,
    pub ledger_path: PathBuf,
    pub ledger_id: String,
    pub request_id: String,
    pub requested_by: String,
    pub composition: RenderSceneComposition,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReadRenderArgs {
    pub state_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderMaterialBinding {
    pub material_id: String,
    pub target_asset_id: String,
    pub material: PbrMaterial,
    pub channel_notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderLightingPlan {
    pub cluster_grid: ClusterGrid,
    pub ambient: AmbientLight,
    pub lights: Vec<RenderLight>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderAnimationBinding {
    pub target_entity_id: String,
    pub rig_id: String,
    pub blend_mode: RenderAnimationBlendMode,
    pub clips: Vec<RenderAnimationClipBlend>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderAnimationBlendMode {
    Replace,
    AdditiveUpperBody,
    LocomotionBlendSpace,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderAnimationClipBlend {
    pub clip_id: String,
    pub source_relative_path: String,
    pub weight: f32,
    pub normalized_time: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderSceneComposition {
    pub scene_id: String,
    pub source_scene_id: String,
    pub camera_mode: String,
    pub layers: Vec<RenderSceneLayer>,
    pub placements: Vec<RenderScenePlacement>,
    pub material_assignments: Vec<RenderSceneMaterialAssignment>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderSceneLayer {
    pub layer_id: String,
    pub kind: String,
    pub visible: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderScenePlacement {
    pub placement_id: String,
    pub asset_id: String,
    pub layer_id: String,
    pub translation: Vec3,
    pub rotation_y_rad: f32,
    pub scale: Vec3,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderSceneMaterialAssignment {
    pub placement_id: String,
    pub material_id: String,
}

pub fn call_mcp_render_tool(
    tool_name: &str,
    arguments: Value,
) -> Result<McpRenderToolCallOutput, EngineError> {
    let route = render_route(tool_name)?;
    match tool_name {
        SET_PBR_MATERIAL_TOOL => set_pbr_material(route, arguments),
        SET_LIGHTING_ANIMATION_POST_TOOL => set_lighting_animation_post(route, arguments),
        COMPOSE_SCENE_TOOL => compose_scene(route, arguments),
        SET_SHADER_GALLERY_TOOL => set_shader_gallery(route, arguments),
        READ_RENDER_TOOL => read_render(route, arguments),
        other => Err(invalid_mcp_render(
            "tool_name",
            format!("{other} is not a registered render MCP tool"),
        )),
    }
}

fn set_pbr_material(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpRenderToolCallOutput, EngineError> {
    validate_mutating_route(&route)?;
    let args: SetPbrMaterialArgs = parse_args(SET_PBR_MATERIAL_TOOL, arguments)?;
    validate_mutation_paths(&args.state_path, &args.ledger_path)?;
    validate_material_binding(&args.binding)?;
    let material_id = args.binding.material_id.clone();
    let mut state = load_or_create_mcp_render_state(&args.state_path, args.state_id)?;
    state.upsert_material(args.binding)?;
    let state_readback = write_mcp_render_state(&args.state_path, &state)?;
    let record = render_record(
        &args.request_id,
        &args.requested_by,
        &route,
        &args.state_path,
        &state_readback,
        "upserted validated PBR material binding",
        vec![material_id.clone()],
        None,
    )?;
    let ledger_readback = write_mcp_render_tool_ledger(&args.ledger_path, args.ledger_id, record)?;
    Ok(output(
        route,
        "MCP render state JSON + render MCP ledger JSON",
        json!({
            "state_path": state_readback.path,
            "state_sha256": state_readback.sha256,
            "material_count": state_readback.state.materials.len(),
            "updated_material_id": material_id
        }),
        Some(state_readback),
        Some(ledger_readback),
    ))
}

fn set_lighting_animation_post(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpRenderToolCallOutput, EngineError> {
    validate_mutating_route(&route)?;
    let args: SetLightingAnimationPostArgs =
        parse_args(SET_LIGHTING_ANIMATION_POST_TOOL, arguments)?;
    validate_mutation_paths(&args.state_path, &args.ledger_path)?;
    let assignment = validate_lighting_plan(&args.lighting)?;
    validate_animation_binding(&args.animation)?;
    args.post_process.validate()?;
    let post_plan =
        build_post_process_plan(args.post_process, args.viewport_width, args.viewport_height)?;
    let mut state = load_or_create_mcp_render_state(&args.state_path, args.state_id)?;
    state.set_lighting_animation_post(args.lighting, args.animation, args.post_process);
    let state_readback = write_mcp_render_state(&args.state_path, &state)?;
    let record = render_record(
        &args.request_id,
        &args.requested_by,
        &route,
        &args.state_path,
        &state_readback,
        "set clustered lights, animation blend, and post-processing plan",
        Vec::new(),
        Some(post_plan.passes.len()),
    )?;
    let ledger_readback = write_mcp_render_tool_ledger(&args.ledger_path, args.ledger_id, record)?;
    Ok(output(
        route,
        "MCP render state JSON + render MCP ledger JSON",
        json!({
            "state_path": state_readback.path,
            "state_sha256": state_readback.sha256,
            "light_count": state_readback.light_count,
            "ambient_name": state_readback
                .state
                .lighting
                .as_ref()
                .map(|lighting| lighting.ambient.name.clone()),
            "directional_light_count": assignment.directional_count(),
            "cluster_count": assignment.cluster_count(),
            "non_empty_cluster_count": assignment.non_empty_cluster_count(),
            "max_cluster_occupancy": assignment.max_cluster_occupancy(),
            "animation_clip_count": state_readback.animation_clip_count,
            "post_pass_count": post_plan.passes.len()
        }),
        Some(state_readback),
        Some(ledger_readback),
    ))
}

fn compose_scene(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpRenderToolCallOutput, EngineError> {
    validate_mutating_route(&route)?;
    let args: ComposeSceneArgs = parse_args(COMPOSE_SCENE_TOOL, arguments)?;
    validate_mutation_paths(&args.state_path, &args.ledger_path)?;
    let mut state = load_or_create_mcp_render_state(&args.state_path, args.state_id)?;
    validate_scene_composition(&args.composition, &state)?;
    let scene_id = args.composition.scene_id.clone();
    state.set_scene_composition(args.composition);
    let state_readback = write_mcp_render_state(&args.state_path, &state)?;
    let record = render_record(
        &args.request_id,
        &args.requested_by,
        &route,
        &args.state_path,
        &state_readback,
        "composed renderable scene from explicit layers, placements, and materials",
        Vec::new(),
        None,
    )?;
    let ledger_readback = write_mcp_render_tool_ledger(&args.ledger_path, args.ledger_id, record)?;
    Ok(output(
        route,
        "MCP render state JSON + render MCP ledger JSON",
        json!({
            "state_path": state_readback.path,
            "state_sha256": state_readback.sha256,
            "scene_id": scene_id,
            "scene_layer_count": state_readback.scene_layer_count,
            "scene_placement_count": state_readback.scene_placement_count,
            "material_assignment_count": state_readback.material_assignment_count
        }),
        Some(state_readback),
        Some(ledger_readback),
    ))
}

fn read_render(
    route: McpDomainTool,
    arguments: Value,
) -> Result<McpRenderToolCallOutput, EngineError> {
    let args: ReadRenderArgs = parse_args(READ_RENDER_TOOL, arguments)?;
    validate_path("state_path", &args.state_path)?;
    let state_readback = read_mcp_render_state(&args.state_path)?;
    Ok(output(
        route,
        "MCP render state JSON",
        json!({
            "state_path": state_readback.path,
            "state_sha256": state_readback.sha256,
            "state": state_readback.state,
            "material_count": state_readback.material_count,
            "light_count": state_readback.light_count,
            "ambient_name": state_readback
                .state
                .lighting
                .as_ref()
                .map(|lighting| lighting.ambient.name.clone()),
            "animation_clip_count": state_readback.animation_clip_count,
            "scene_layer_count": state_readback.scene_layer_count,
            "scene_placement_count": state_readback.scene_placement_count,
            "material_assignment_count": state_readback.material_assignment_count,
            "shader_gallery_material_count": state_readback.shader_gallery_material_count,
            "shader_gallery_selected_preset": state_readback.shader_gallery_selected_preset,
            "shader_gallery_custom_wgsl_id": state_readback.shader_gallery_custom_wgsl_id
        }),
        Some(state_readback),
        None,
    ))
}

pub(super) fn output(
    route: McpDomainTool,
    source_of_truth: &str,
    result: Value,
    state_readback: Option<McpRenderStateReadback>,
    ledger_readback: Option<McpRenderToolLedgerReadback>,
) -> McpRenderToolCallOutput {
    McpRenderToolCallOutput {
        tool_name: route.tool_name,
        operation_id: route.operation_id,
        source_of_truth: source_of_truth.to_string(),
        result,
        state_readback,
        ledger_readback,
    }
}

pub(super) fn render_record(
    request_id: &str,
    requested_by: &str,
    route: &McpDomainTool,
    state_path: &Path,
    state: &McpRenderStateReadback,
    action_summary: &str,
    affected_material_ids: Vec<String>,
    post_pass_count: Option<usize>,
) -> Result<McpRenderToolRecord, EngineError> {
    validate_single_line("request_id", request_id)?;
    validate_single_line("requested_by", requested_by)?;
    Ok(McpRenderToolRecord {
        request_id: request_id.to_string(),
        requested_by: requested_by.to_string(),
        tool_name: route.tool_name.clone(),
        operation_id: route.operation_id.clone(),
        state_path: state_path.display().to_string(),
        state_sha256: state.sha256.clone(),
        state_bytes: state.bytes,
        state_update_count: state.state.update_count,
        action_summary: action_summary.to_string(),
        affected_material_ids,
        light_count: state.light_count,
        animation_clip_count: state.animation_clip_count,
        scene_id: state
            .state
            .scene
            .as_ref()
            .map(|scene| scene.scene_id.clone()),
        scene_placement_count: state.scene_placement_count,
        post_pass_count,
        shader_gallery_selected_preset: state.shader_gallery_selected_preset.clone(),
        shader_gallery_material_count: state.shader_gallery_material_count,
        custom_wgsl_shader_id: state.shader_gallery_custom_wgsl_id.clone(),
    })
}

fn render_route(tool_name: &str) -> Result<McpDomainTool, EngineError> {
    let manifest = default_mcp_domain_toolset_manifest()?;
    let domain = manifest
        .domains
        .into_iter()
        .find(|domain| domain.domain_id == "render_materials")
        .ok_or_else(|| invalid_mcp_render("domain", "missing render_materials domain"))?;
    domain
        .tools
        .into_iter()
        .find(|tool| tool.tool_name == tool_name)
        .ok_or_else(|| {
            invalid_mcp_render(
                "tool_name",
                format!("{tool_name} is not registered in render_materials"),
            )
        })
}

pub(super) fn validate_mutating_route(route: &McpDomainTool) -> Result<(), EngineError> {
    if !route.mutates_state
        || !route.requires_lowering
        || !route.requires_ward
        || !route.records_ledger
        || route.fsv_readback_tool_name != READ_RENDER_TOOL
    {
        return Err(invalid_mcp_render(
            "route",
            format!("{} is not a guarded render mutation route", route.tool_name),
        ));
    }
    Ok(())
}

pub(super) fn validate_mutation_paths(
    state_path: &Path,
    ledger_path: &Path,
) -> Result<(), EngineError> {
    validate_path("state_path", state_path)?;
    validate_path("ledger_path", ledger_path)
}

fn validate_path(field: &str, path: &Path) -> Result<(), EngineError> {
    if path.as_os_str().is_empty() {
        return Err(invalid_mcp_render(field, "path must be non-empty"));
    }
    Ok(())
}

pub(super) fn parse_args<T: DeserializeOwned>(
    tool_name: &str,
    value: Value,
) -> Result<T, EngineError> {
    serde_json::from_value(value).map_err(|error| {
        invalid_mcp_render(
            "arguments",
            format!("decode arguments for {tool_name}: {error}"),
        )
    })
}

pub(super) fn invalid_mcp_render(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> EngineError {
    let field = format!("editor.mcp_render_tools.{}", field.into());
    let reason = reason.into();
    tracing::error!(
        target: "litd_editor::mcp_render_tools",
        field = %field,
        reason = %reason,
        "invalid render MCP tool call"
    );
    EngineError::UiRenderInvalidConfig { field, reason }
}

#[cfg(test)]
#[path = "mcp_render_tools_tests.rs"]
mod tests;
