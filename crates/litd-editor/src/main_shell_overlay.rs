use std::env;

#[path = "main_shell_overlay_marks.rs"]
mod main_shell_overlay_marks;
#[path = "main_shell_overlay_text.rs"]
mod main_shell_overlay_text;

use litd_editor::shell::{
    DockPanel, DockPanelKind, EditorMode, build_editor_shell_plan, rect_summary, switch_editor_mode,
};
use litd_engine::{
    EngineError,
    math::Vec2,
    render::{OverlayRect, ui::UiRect},
};
use main_shell_overlay_marks::{build_mode_tab_rects, build_overlay_rects};

#[derive(Debug, Clone)]
pub struct EditorShellRuntime {
    frame: EditorShellRuntimeFrame,
    mode_switch_count: u32,
}

#[derive(Debug, Clone)]
pub struct EditorShellRuntimeFrame {
    pub overlay_rects: Vec<OverlayRect>,
    pub active_mode: EditorMode,
    pub mode_tabs: String,
    pub active_inspector_title: String,
    pub active_inspector_tool_id: String,
    pub dock_panel_count: usize,
    pub dock_panels: String,
    pub viewport_rect: String,
    pub minimap_rect: String,
    pub status_rect: String,
    pub camera: String,
    pub reference_images: String,
    mode_tab_rects: Vec<ModeTabRect>,
}

#[derive(Debug, Clone)]
pub struct EditorShellRuntimeEvidence {
    pub overlay_rect_count: usize,
    pub active_mode: EditorMode,
    pub mode_tabs: String,
    pub active_inspector_title: String,
    pub active_inspector_tool_id: String,
    pub dock_panel_count: usize,
    pub dock_panels: String,
    pub viewport_rect: String,
    pub minimap_rect: String,
    pub status_rect: String,
    pub camera: String,
    pub reference_images: String,
    pub mode_tab_hit_rects: String,
    pub mode_switch_count: u32,
}

#[derive(Debug, Clone)]
pub(super) struct ModeTabRect {
    pub(super) mode: EditorMode,
    pub(super) rect: UiRect,
}

impl EditorShellRuntime {
    pub fn new(width: u32, height: u32) -> Result<Self, EngineError> {
        let mode = initial_mode_from_env()?;
        Ok(Self {
            frame: build_frame(width, height, mode)?,
            mode_switch_count: 0,
        })
    }

    pub fn frame(&self) -> &EditorShellRuntimeFrame {
        &self.frame
    }

    pub fn rebuild_for_size(&mut self, width: u32, height: u32) -> Result<(), EngineError> {
        self.frame = build_frame(width, height, self.frame.active_mode)?;
        Ok(())
    }

    pub fn handle_click(
        &mut self,
        position: (f64, f64),
    ) -> Result<Option<EditorMode>, EngineError> {
        let point = Vec2::new(position.0 as f32, position.1 as f32);
        let Some(mode) = self
            .frame
            .mode_tab_rects
            .iter()
            .find(|tab| rect_contains(tab.rect, point))
            .map(|tab| tab.mode)
        else {
            return Ok(None);
        };
        if mode != self.frame.active_mode {
            self.frame = build_frame(self.frame_width(), self.frame_height(), mode)?;
            self.mode_switch_count += 1;
        }
        Ok(Some(mode))
    }

    pub fn evidence(&self) -> EditorShellRuntimeEvidence {
        EditorShellRuntimeEvidence {
            overlay_rect_count: self.frame.overlay_rects.len(),
            active_mode: self.frame.active_mode,
            mode_tabs: self.frame.mode_tabs.clone(),
            active_inspector_title: self.frame.active_inspector_title.clone(),
            active_inspector_tool_id: self.frame.active_inspector_tool_id.clone(),
            dock_panel_count: self.frame.dock_panel_count,
            dock_panels: self.frame.dock_panels.clone(),
            viewport_rect: self.frame.viewport_rect.clone(),
            minimap_rect: self.frame.minimap_rect.clone(),
            status_rect: self.frame.status_rect.clone(),
            camera: self.frame.camera.clone(),
            reference_images: self.frame.reference_images.clone(),
            mode_tab_hit_rects: self.frame.mode_tab_summary(),
            mode_switch_count: self.mode_switch_count,
        }
    }

    fn frame_width(&self) -> u32 {
        self.frame
            .overlay_rects
            .first()
            .map(|rect| rect.max_px.x.round() as u32)
            .unwrap_or(0)
    }

    fn frame_height(&self) -> u32 {
        self.frame
            .overlay_rects
            .first()
            .map(|rect| rect.max_px.y.round() as u32)
            .unwrap_or(0)
    }
}

impl EditorShellRuntimeFrame {
    fn mode_tab_summary(&self) -> String {
        self.mode_tab_rects
            .iter()
            .map(|tab| format!("{:?}:{}", tab.mode, rect_summary(tab.rect)))
            .collect::<Vec<_>>()
            .join("|")
    }
}

pub fn format_shell_stats(evidence: &EditorShellRuntimeEvidence) -> String {
    format!(
        "shell_overlay_rect_count={}\n\
         shell_active_mode={:?}\n\
         shell_mode_tabs={}\n\
         shell_mode_tab_hit_rects={}\n\
         shell_mode_switch_count={}\n\
         shell_active_inspector={}\n\
         shell_active_inspector_tool_id={}\n\
         shell_dock_panel_count={}\n\
         shell_dock_panels={}\n\
         shell_viewport_rect={}\n\
         shell_minimap_rect={}\n\
         shell_status_rect={}\n\
         shell_camera={}\n\
         shell_reference_images={}\n",
        evidence.overlay_rect_count,
        evidence.active_mode,
        evidence.mode_tabs,
        evidence.mode_tab_hit_rects,
        evidence.mode_switch_count,
        evidence.active_inspector_title,
        evidence.active_inspector_tool_id,
        evidence.dock_panel_count,
        evidence.dock_panels,
        evidence.viewport_rect,
        evidence.minimap_rect,
        evidence.status_rect,
        evidence.camera,
        evidence.reference_images,
    )
}

fn initial_mode_from_env() -> Result<EditorMode, EngineError> {
    match env::var("LITD_EDITOR_MODE") {
        Ok(value) => parse_mode(&value),
        Err(env::VarError::NotPresent) => Ok(EditorMode::Terrain),
        Err(err) => invalid_shell_runtime("mode.env", format!("LITD_EDITOR_MODE: {err}")),
    }
}

fn parse_mode(value: &str) -> Result<EditorMode, EngineError> {
    let normalized = value.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    match normalized.as_str() {
        "terrain" => Ok(EditorMode::Terrain),
        "objects" => Ok(EditorMode::Objects),
        "triggers" => Ok(EditorMode::Triggers),
        "cinematics" => Ok(EditorMode::Cinematics),
        "vfx" => Ok(EditorMode::Vfx),
        "ai_co_author" | "aicoauthor" | "ai" => Ok(EditorMode::AiCoAuthor),
        _ => invalid_shell_runtime("mode.env", format!("unknown LITD_EDITOR_MODE '{value}'")),
    }
}

fn build_frame(
    width: u32,
    height: u32,
    active_mode: EditorMode,
) -> Result<EditorShellRuntimeFrame, EngineError> {
    let base = build_editor_shell_plan(litd_engine::render::ui::UiRenderSettings {
        viewport_width: width,
        viewport_height: height,
    })?;
    let plan = if active_mode == EditorMode::Terrain {
        base
    } else {
        switch_editor_mode(&base, active_mode)?
    };
    let mode_tab_rects = build_mode_tab_rects(&plan)?;
    let overlay_rects = build_overlay_rects(&plan, &mode_tab_rects)?;
    let minimap_rect = required_panel(&plan, DockPanelKind::Minimap)?.rect_px;
    let status_rect = required_panel(&plan, DockPanelKind::StatusStrip)?.rect_px;
    Ok(EditorShellRuntimeFrame {
        overlay_rects,
        active_mode: plan.active_mode,
        mode_tabs: plan.mode_tab_summary(),
        active_inspector_title: plan.active_inspector.title.clone(),
        active_inspector_tool_id: plan.active_inspector.tool_id.clone(),
        dock_panel_count: plan.dock_panels.len(),
        dock_panels: plan.dock_panel_summary(),
        viewport_rect: rect_summary(plan.viewport.rect_px),
        minimap_rect: rect_summary(minimap_rect),
        status_rect: rect_summary(status_rect),
        camera: format!(
            "target={:.1},{:.1},{:.1};distance={:.1};yaw={:.1};pitch={:.1}",
            plan.viewport.camera.target_world.x,
            plan.viewport.camera.target_world.y,
            plan.viewport.camera.target_world.z,
            plan.viewport.camera.distance,
            plan.viewport.camera.yaw_degrees,
            plan.viewport.camera.pitch_degrees,
        ),
        reference_images: plan.reference_image_list(),
        mode_tab_rects,
    })
}

fn rect_contains(rect: UiRect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

pub(super) fn required_panel(
    plan: &litd_editor::shell::EditorShellPlan,
    kind: DockPanelKind,
) -> Result<&DockPanel, EngineError> {
    plan.panel(kind)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: format!("editor.shell.runtime.{kind:?}"),
            reason: "required shell panel missing".to_string(),
        })
}

fn invalid_shell_runtime<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(EngineError::UiRenderInvalidConfig {
        field: format!("editor.shell.runtime.{}", field.into()),
        reason: reason.into(),
    })
}

#[cfg(test)]
#[path = "main_shell_overlay_tests.rs"]
mod tests;
