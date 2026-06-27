use std::env;

use egui::Color32;
use litd_editor::shell::{
    DockPanelKind, EditorMode, EditorShellPlan, build_editor_shell_plan, persist_shell_state,
    pop_out_panel, reattach_panel, rect_summary, restore_shell_state, switch_editor_mode,
};
use litd_engine::{
    EngineError,
    math::Vec2 as EngineVec2,
    render::{
        editor_world::{
            EditorViewportRect, EditorWorldCameraState, reference_editor_world_scene_metrics,
        },
        ui::{UiRect, UiRenderSettings},
    },
};

use crate::main_editor_assets::AssetIcon;

#[path = "main_editor_panels.rs"]
mod main_editor_panels;

const PANEL_BG: Color32 = Color32::from_rgb(18, 24, 35);
const PANEL_BG_SOFT: Color32 = Color32::from_rgb(32, 42, 58);
const GOLD: Color32 = Color32::from_rgb(222, 179, 98);
const GOLD_DEEP: Color32 = Color32::from_rgb(123, 91, 45);
const TEXT: Color32 = Color32::from_rgb(236, 232, 214);
const TEXT_DIM: Color32 = Color32::from_rgb(161, 170, 181);
const GOOD: Color32 = Color32::from_rgb(87, 206, 117);

#[derive(Debug, Clone)]
pub struct EditorShellRuntime {
    plan: EditorShellPlan,
    mode_switch_count: u32,
    inspector_popout_count: u32,
    inspector_reattach_count: u32,
    brush_radius: f32,
    falloff: f32,
    scale_min: f32,
    scale_max: f32,
    density: f32,
    placement: PlacementMode,
    ai_prompt: String,
    selected_asset: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlacementMode {
    RandomRotation,
    AlignToNormal,
    GridSnap,
}

#[derive(Debug, Clone)]
pub struct EditorShellRuntimeEvidence {
    pub frontend_kind: &'static str,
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
    pub mode_switch_count: u32,
    pub inspector_docked: bool,
    pub inspector_popout_count: u32,
    pub inspector_reattach_count: u32,
    pub operational_control_count: u32,
    pub world_scene_primitives: u32,
    pub selected_asset_label: &'static str,
}

impl EditorShellRuntime {
    pub fn new(width: u32, height: u32) -> Result<Self, EngineError> {
        let mode = initial_mode_from_env()?;
        let base = build_editor_shell_plan(UiRenderSettings {
            viewport_width: width,
            viewport_height: height,
        })?;
        let plan = if mode == EditorMode::Terrain {
            base
        } else {
            switch_editor_mode(&base, mode)?
        };
        Ok(Self {
            plan,
            mode_switch_count: 0,
            inspector_popout_count: 0,
            inspector_reattach_count: 0,
            brush_radius: 64.0,
            falloff: 0.5,
            scale_min: 0.8,
            scale_max: 1.2,
            density: 50.0,
            placement: PlacementMode::RandomRotation,
            ai_prompt: "Generate a cursed forest path with ancient trees and glowing mushrooms."
                .to_string(),
            selected_asset: 0,
        })
    }

    pub fn rebuild_for_size(&mut self, width: u32, height: u32) -> Result<(), EngineError> {
        let persistence = persist_shell_state(&self.plan)?;
        self.plan = restore_shell_state(
            UiRenderSettings {
                viewport_width: width,
                viewport_height: height,
            },
            &persistence,
        )?;
        Ok(())
    }

    pub fn switch_mode(&mut self, mode: EditorMode) -> Result<(), EngineError> {
        if mode != self.plan.active_mode {
            self.plan = switch_editor_mode(&self.plan, mode)?;
            self.mode_switch_count += 1;
        }
        Ok(())
    }

    pub fn pop_out_inspector(&mut self) -> Result<(), EngineError> {
        if !self.inspector_docked() {
            return Ok(());
        }
        let width = self.plan.settings.viewport_width as f32;
        let height = self.plan.settings.viewport_height as f32;
        let floating = UiRect::new(
            EngineVec2::new((width - 430.0).max(64.0), 92.0),
            EngineVec2::new((width - 38.0).max(460.0), (height - 86.0).max(300.0)),
        )?;
        self.plan = pop_out_panel(&self.plan, DockPanelKind::RightInspector, floating)?;
        self.inspector_popout_count += 1;
        Ok(())
    }

    pub fn reattach_inspector(&mut self) -> Result<(), EngineError> {
        if self.inspector_docked() {
            return Ok(());
        }
        self.plan = reattach_panel(&self.plan, DockPanelKind::RightInspector)?;
        self.inspector_reattach_count += 1;
        Ok(())
    }

    pub fn evidence(&self) -> EditorShellRuntimeEvidence {
        let minimap = self.panel_rect(DockPanelKind::Minimap);
        let status = self.panel_rect(DockPanelKind::StatusStrip);
        EditorShellRuntimeEvidence {
            frontend_kind: "egui_wgpu_operational_editor",
            active_mode: self.plan.active_mode,
            mode_tabs: self.plan.mode_tab_summary(),
            active_inspector_title: self.plan.active_inspector.title.clone(),
            active_inspector_tool_id: self.plan.active_inspector.tool_id.clone(),
            dock_panel_count: self.plan.dock_panels.len(),
            dock_panels: self.plan.dock_panel_summary(),
            viewport_rect: rect_summary(self.plan.viewport.rect_px),
            minimap_rect: minimap.map(rect_summary).unwrap_or_default(),
            status_rect: status.map(rect_summary).unwrap_or_default(),
            camera: format!(
                "target={:.1},{:.1},{:.1};distance={:.1};yaw={:.1};pitch={:.1}",
                self.plan.viewport.camera.target_world.x,
                self.plan.viewport.camera.target_world.y,
                self.plan.viewport.camera.target_world.z,
                self.plan.viewport.camera.distance,
                self.plan.viewport.camera.yaw_degrees,
                self.plan.viewport.camera.pitch_degrees,
            ),
            reference_images: self.plan.reference_image_list(),
            mode_switch_count: self.mode_switch_count,
            inspector_docked: self.inspector_docked(),
            inspector_popout_count: self.inspector_popout_count,
            inspector_reattach_count: self.inspector_reattach_count,
            operational_control_count: self.operational_control_count(),
            world_scene_primitives: reference_editor_world_scene_metrics()
                .map(|metrics| metrics.triangle_count)
                .expect("editor world reference scene metrics must be valid"),
            selected_asset_label: asset_catalog()[self.selected_asset].label,
        }
    }

    pub fn viewport_rect_for_surface(
        &self,
        surface_width: u32,
        surface_height: u32,
    ) -> Result<EditorViewportRect, EngineError> {
        let rect = self.plan.viewport.rect_px;
        EditorViewportRect::from_float_bounds(
            rect.min.x,
            rect.min.y,
            rect.max.x,
            rect.max.y,
            surface_width,
            surface_height,
        )
    }

    pub fn world_camera_state(&self) -> EditorWorldCameraState {
        let camera = self.plan.viewport.camera;
        EditorWorldCameraState {
            target_world: camera.target_world,
            distance: camera.distance,
            yaw_degrees: camera.yaw_degrees,
            pitch_degrees: camera.pitch_degrees,
        }
    }

    fn inspector_docked(&self) -> bool {
        self.plan
            .panel(DockPanelKind::RightInspector)
            .map(|panel| panel.docked)
            .unwrap_or(false)
    }

    fn panel_rect(&self, kind: DockPanelKind) -> Option<UiRect> {
        self.plan.panel(kind).map(|panel| panel.rect_px)
    }

    fn operational_control_count(&self) -> u32 {
        6 + self.plan.mode_tabs.len() as u32
            + self.plan.active_inspector.primary_controls.len() as u32
    }
}

impl PlacementMode {
    fn label(self) -> &'static str {
        match self {
            Self::RandomRotation => "Random Rotation",
            Self::AlignToNormal => "Align To Normal",
            Self::GridSnap => "Grid Snap",
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct AssetEntry {
    label: &'static str,
    icon: AssetIcon,
}

fn asset_catalog() -> &'static [AssetEntry] {
    &[
        AssetEntry {
            label: "Unit_Knight",
            icon: AssetIcon::Knight,
        },
        AssetEntry {
            label: "Unit_Wizard",
            icon: AssetIcon::Wizard,
        },
        AssetEntry {
            label: "Building_Tower_Ruined",
            icon: AssetIcon::Tower,
        },
        AssetEntry {
            label: "Doodad_Tombs stone",
            icon: AssetIcon::Tombstone,
        },
        AssetEntry {
            label: "VFX_Fire_Ball",
            icon: AssetIcon::Fire,
        },
        AssetEntry {
            label: "VFX_Magic_Rune",
            icon: AssetIcon::Rune,
        },
        AssetEntry {
            label: "Doodad_Pine",
            icon: AssetIcon::Tree,
        },
        AssetEntry {
            label: "Doodad_Rocks",
            icon: AssetIcon::Rocks,
        },
    ]
}

pub fn format_shell_stats(evidence: &EditorShellRuntimeEvidence) -> String {
    format!(
        "shell_frontend={}\n\
         shell_active_mode={:?}\n\
         shell_mode_tabs={}\n\
         shell_mode_switch_count={}\n\
         shell_active_inspector={}\n\
         shell_active_inspector_tool_id={}\n\
         shell_inspector_docked={}\n\
         shell_inspector_popout_count={}\n\
         shell_inspector_reattach_count={}\n\
         shell_operational_control_count={}\n\
         shell_world_scene_primitives={}\n\
         shell_selected_asset={}\n\
         shell_dock_panel_count={}\n\
         shell_dock_panels={}\n\
         shell_viewport_rect={}\n\
         shell_minimap_rect={}\n\
         shell_status_rect={}\n\
         shell_camera={}\n\
         shell_reference_images={}\n",
        evidence.frontend_kind,
        evidence.active_mode,
        evidence.mode_tabs,
        evidence.mode_switch_count,
        evidence.active_inspector_title,
        evidence.active_inspector_tool_id,
        evidence.inspector_docked,
        evidence.inspector_popout_count,
        evidence.inspector_reattach_count,
        evidence.operational_control_count,
        evidence.world_scene_primitives,
        evidence.selected_asset_label,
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
#[path = "main_editor_ui_tests.rs"]
mod tests;
