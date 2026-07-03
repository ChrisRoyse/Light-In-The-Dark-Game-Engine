use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use litd_engine::{
    EngineError,
    app::AppFrameStats,
    game_package::{RuntimePackageDocumentSummary, RuntimePackageReadback},
    input::InputStats,
    render::{
        FrameStats, RendererInfo,
        editor_world::{EditorWorldCameraState, EditorWorldRenderEvidence},
    },
};
use litd_hash::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::runtime_audio::RuntimeAudioState;

pub const RUNTIME_HOST_STATE_SCHEMA: &str = "litd.game.runtime_host.state.v1";
const STATE_IO_RETRY_ATTEMPTS: u32 = 96;
const STATE_IO_RETRY_DELAY: Duration = Duration::from_millis(25);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeHostState {
    pub schema: String,
    pub status: String,
    pub package_path: String,
    pub package_id: String,
    pub package_sha256: String,
    pub runtime_id: String,
    pub document_fingerprint: String,
    pub play_build_fingerprint: String,
    pub document_summary: RuntimePackageDocumentSummary,
    pub app_frame: Option<RuntimeAppFrameState>,
    pub render_frame: Option<RuntimeRenderFrameState>,
    pub renderer: Option<RuntimeRendererState>,
    pub world: Option<RuntimeWorldState>,
    pub audio: Option<RuntimeAudioState>,
    pub input: RuntimeInputState,
    pub camera: Option<RuntimeCameraState>,
    pub counters: RuntimeCounterState,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeHostStateReadback {
    pub path: String,
    pub bytes: usize,
    pub sha256: String,
    pub state: RuntimeHostState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeCounterState {
    pub runtime_start_calls: u64,
    pub fixed_tick_total: u64,
    pub update_total: u64,
    pub runtime_shutdown_calls: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeAppFrameState {
    pub frame_index: u64,
    pub fixed_steps: u32,
    pub dropped_fixed_steps: u32,
    pub module_fixed_updates: u32,
    pub module_updates: u32,
    pub sleep_hint_ns: u128,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeRenderFrameState {
    pub frame_index: u64,
    pub gpu_context_id: u64,
    pub width: u32,
    pub height: u32,
    pub render_graph_passes: u32,
    pub draw_calls: u32,
    pub frame_ns: u128,
    pub clear_color: [f64; 4],
    pub budget_ok: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeRendererState {
    pub gpu_context_id: u64,
    pub adapter_name: String,
    pub backend: String,
    pub device_type: String,
    pub surface_format: String,
    pub present_mode: String,
    pub width: u32,
    pub height: u32,
    pub render_graph_passes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeWorldState {
    pub renderer_kind: String,
    pub scene_name: String,
    pub scene_source_id: String,
    pub scene_source_path: String,
    pub scene_is_blank: bool,
    pub viewport_rect: String,
    pub triangle_count: u32,
    pub visible_triangle_count: u32,
    pub draw_calls: u32,
    pub visual_preset_id: String,
    pub reference_images: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeInputState {
    pub frame_index: u64,
    pub action_count: usize,
    pub binding_count: usize,
    pub active_binding_count: usize,
    pub events_seen: u64,
    pub cursor_position: Option<(f64, f64)>,
    pub camera_forward_down: bool,
    pub confirm_down: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeCameraState {
    pub target_world: [f32; 3],
    pub distance: f32,
    pub yaw_degrees: f32,
    pub pitch_degrees: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct RuntimeInputSnapshot {
    pub stats: InputStats,
    pub camera_forward_down: bool,
    pub confirm_down: bool,
}

pub struct RuntimeHostStateParts<'a> {
    pub status: &'a str,
    pub package: &'a RuntimePackageReadback,
    pub counters: RuntimeCounterState,
    pub input: RuntimeInputSnapshot,
    pub app_frame: Option<&'a AppFrameStats>,
    pub render_frame: Option<&'a FrameStats>,
    pub renderer: Option<&'a RendererInfo>,
    pub world: Option<&'a EditorWorldRenderEvidence>,
    pub audio: Option<&'a RuntimeAudioState>,
    pub camera: Option<EditorWorldCameraState>,
    pub last_error: Option<String>,
}

pub fn build_runtime_host_state(parts: RuntimeHostStateParts<'_>) -> RuntimeHostState {
    RuntimeHostState {
        schema: RUNTIME_HOST_STATE_SCHEMA.to_string(),
        status: parts.status.to_string(),
        package_path: parts.package.package_path.clone(),
        package_id: parts.package.package_id.clone(),
        package_sha256: parts.package.package_sha256.clone(),
        runtime_id: parts.package.runtime_id.clone(),
        document_fingerprint: parts.package.document_fingerprint.clone(),
        play_build_fingerprint: parts.package.play_build_fingerprint.clone(),
        document_summary: parts.package.document_summary.clone(),
        app_frame: parts.app_frame.map(RuntimeAppFrameState::from),
        render_frame: parts.render_frame.map(RuntimeRenderFrameState::from),
        renderer: parts.renderer.map(RuntimeRendererState::from),
        world: parts.world.map(RuntimeWorldState::from),
        audio: parts.audio.cloned(),
        input: RuntimeInputState::from(parts.input),
        camera: parts.camera.map(RuntimeCameraState::from),
        counters: parts.counters,
        last_error: parts.last_error,
    }
}

pub fn write_runtime_state_with_readback(
    path: &Path,
    state: &RuntimeHostState,
) -> Result<RuntimeHostStateReadback, EngineError> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| {
            runtime_state_error(
                "state.parent",
                format!("create {}: {error}", parent.display()),
            )
        })?;
    }
    let bytes =
        serde_json::to_vec_pretty(state).map_err(|error| EngineError::SerializationFailed {
            format: "json",
            reason: format!("serialize litd-game runtime state: {error}"),
        })?;
    replace_state_file(path, &bytes)?;
    let readback = retry_io("state.read", path, || fs::read(path))?;
    if readback != bytes {
        return Err(runtime_state_error(
            "state.verify",
            "runtime state JSON changed after write",
        ));
    }
    let parsed = serde_json::from_slice::<RuntimeHostState>(&readback).map_err(|error| {
        EngineError::SerializationFailed {
            format: "json",
            reason: format!("parse runtime state readback: {error}"),
        }
    })?;
    Ok(RuntimeHostStateReadback {
        path: path.display().to_string(),
        bytes: readback.len(),
        sha256: sha256_hex(&readback),
        state: parsed,
    })
}

pub fn normalize_state_path(path: PathBuf) -> Result<PathBuf, EngineError> {
    if path.as_os_str().is_empty() {
        return Err(runtime_state_error(
            "state.path",
            "runtime state path must be non-empty",
        ));
    }
    Ok(path)
}

impl From<&AppFrameStats> for RuntimeAppFrameState {
    fn from(stats: &AppFrameStats) -> Self {
        Self {
            frame_index: stats.frame_index,
            fixed_steps: stats.fixed_steps,
            dropped_fixed_steps: stats.dropped_fixed_steps,
            module_fixed_updates: stats.module_fixed_updates,
            module_updates: stats.module_updates,
            sleep_hint_ns: stats.sleep_hint_ns,
        }
    }
}

impl From<&FrameStats> for RuntimeRenderFrameState {
    fn from(stats: &FrameStats) -> Self {
        Self {
            frame_index: stats.frame_index,
            gpu_context_id: stats.gpu_context_id,
            width: stats.width,
            height: stats.height,
            render_graph_passes: stats.render_graph_passes,
            draw_calls: stats.draw_calls,
            frame_ns: stats.frame_ns,
            clear_color: stats.clear_color,
            budget_ok: stats.budget_ok,
        }
    }
}

impl From<&RendererInfo> for RuntimeRendererState {
    fn from(info: &RendererInfo) -> Self {
        Self {
            gpu_context_id: info.gpu_context_id,
            adapter_name: info.adapter.name.clone(),
            backend: info.adapter.backend.clone(),
            device_type: info.adapter.device_type.clone(),
            surface_format: info.surface_format.clone(),
            present_mode: info.present_mode.clone(),
            width: info.width,
            height: info.height,
            render_graph_passes: info.render_graph_passes,
        }
    }
}

impl From<&EditorWorldRenderEvidence> for RuntimeWorldState {
    fn from(world: &EditorWorldRenderEvidence) -> Self {
        Self {
            renderer_kind: world.renderer_kind.to_string(),
            scene_name: world.scene_name.clone(),
            scene_source_id: world.scene_source_id.clone(),
            scene_source_path: world.scene_source_path.clone(),
            scene_is_blank: world.scene_is_blank,
            viewport_rect: world.viewport_rect.clone(),
            triangle_count: world.triangle_count,
            visible_triangle_count: world.visible_triangle_count,
            draw_calls: world.draw_calls,
            visual_preset_id: world.visual_preset_id.to_string(),
            reference_images: world.visual_preset_reference_images.clone(),
        }
    }
}

impl From<RuntimeInputSnapshot> for RuntimeInputState {
    fn from(input: RuntimeInputSnapshot) -> Self {
        Self {
            frame_index: input.stats.frame_index,
            action_count: input.stats.action_count,
            binding_count: input.stats.binding_count,
            active_binding_count: input.stats.active_binding_count,
            events_seen: input.stats.events_seen,
            cursor_position: input.stats.cursor_position,
            camera_forward_down: input.camera_forward_down,
            confirm_down: input.confirm_down,
        }
    }
}

impl From<EditorWorldCameraState> for RuntimeCameraState {
    fn from(camera: EditorWorldCameraState) -> Self {
        Self {
            target_world: camera.target_world.to_array(),
            distance: camera.distance,
            yaw_degrees: camera.yaw_degrees,
            pitch_degrees: camera.pitch_degrees,
        }
    }
}

fn runtime_state_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    let field = format!("litd_game.runtime.{}", field.into());
    let reason = reason.into();
    tracing::error!(
        field = %field,
        reason = %reason,
        code = "LITD-GAME-RUNTIME-STATE",
        "litd-game runtime state operation failed"
    );
    EngineError::GamePackageInvalidConfig { field, reason }
}

fn replace_state_file(path: &Path, bytes: &[u8]) -> Result<(), EngineError> {
    let tmp_path = state_tmp_path(path);
    fs::write(&tmp_path, bytes).map_err(|error| {
        runtime_state_error(
            "state.write_tmp",
            format!("write {}: {error}", tmp_path.display()),
        )
    })?;
    let result = retry_io("state.replace", path, || {
        if path.exists() {
            fs::remove_file(path)?;
        }
        fs::rename(&tmp_path, path)
    });
    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    result
}

fn retry_io<T, F>(field: &'static str, path: &Path, mut op: F) -> Result<T, EngineError>
where
    F: FnMut() -> std::io::Result<T>,
{
    let mut last_error = None;
    for attempt in 1..=STATE_IO_RETRY_ATTEMPTS {
        match op() {
            Ok(value) => return Ok(value),
            Err(error) => {
                last_error = Some(error);
                tracing::warn!(
                    field,
                    path = %path.display(),
                    attempt,
                    max_attempts = STATE_IO_RETRY_ATTEMPTS,
                    code = "LITD-GAME-RUNTIME-STATE-RETRY",
                    "runtime state IO attempt failed; retrying before failing closed"
                );
                thread::sleep(STATE_IO_RETRY_DELAY);
            }
        }
    }
    let error = last_error
        .map(|error| error.to_string())
        .unwrap_or_else(|| "unknown IO error".to_string());
    Err(runtime_state_error(
        field,
        format!(
            "{} failed after {STATE_IO_RETRY_ATTEMPTS} attempts: {error}",
            path.display()
        ),
    ))
}

fn state_tmp_path(path: &Path) -> PathBuf {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("runtime-state.json");
    path.with_file_name(format!("{file_name}.{}.tmp", std::process::id()))
}
