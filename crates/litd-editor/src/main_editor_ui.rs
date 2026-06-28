use std::env;

use egui::Color32;
use litd_editor::asset_scene::EditorAssetSceneReport;
use litd_editor::asset_vault::{AssetVaultCatalog, AssetVaultRecord};
use litd_editor::shell::{
    DockPanelKind, EditorMode, EditorShellPlan, build_editor_shell_plan, persist_shell_state,
    pop_out_panel, reattach_panel, rect_summary, restore_shell_state, switch_editor_mode,
};
use litd_engine::{
    EngineError,
    math::Vec2 as EngineVec2,
    render::{
        editor_world::EditorWorldCameraState,
        ui::{UiRect, UiRenderSettings},
    },
};

use crate::main_editor_assets::AssetIcon;

#[path = "main_editor_content_browser.rs"]
mod main_editor_content_browser;
#[path = "main_editor_evidence.rs"]
mod main_editor_evidence;
#[path = "main_editor_frame.rs"]
mod main_editor_frame;
#[path = "main_editor_minimap.rs"]
mod main_editor_minimap;
#[path = "main_editor_panels.rs"]
mod main_editor_panels;

pub use main_editor_evidence::{
    format_shell_stats, logical_surface_size_from_physical, validate_pixels_per_point,
};
use main_editor_minimap::EditorMinimapModel;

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
    asset_entries: Vec<AssetEntry>,
    asset_vault_record_count: usize,
    asset_vault_usable_record_count: usize,
    asset_vault_sources: String,
    asset_vault_manifests: String,
    world_scene_primitives: u32,
    minimap: EditorMinimapModel,
    minimap_layers: MinimapLayerVisibility,
    minimap_navigation_count: u32,
    last_minimap_navigation_xz: Option<[f32; 2]>,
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
    pub layout_units: &'static str,
    pub logical_surface_size: String,
    pub physical_surface_size: String,
    pub pixels_per_point: f32,
    pub active_mode: EditorMode,
    pub mode_tabs: String,
    pub active_inspector_title: String,
    pub active_inspector_tool_id: String,
    pub dock_panel_count: usize,
    pub dock_panels: String,
    pub dock_panels_physical: String,
    pub viewport_rect: String,
    pub viewport_rect_physical: String,
    pub viewport_capture_region: String,
    pub minimap_rect: String,
    pub minimap_rect_physical: String,
    pub status_rect: String,
    pub status_rect_physical: String,
    pub camera: String,
    pub reference_images: String,
    pub mode_switch_count: u32,
    pub inspector_docked: bool,
    pub inspector_popout_count: u32,
    pub inspector_reattach_count: u32,
    pub operational_control_count: u32,
    pub world_scene_primitives: u32,
    pub minimap_source_id: String,
    pub minimap_source_path: String,
    pub minimap_source_kind: String,
    pub minimap_world_bounds: String,
    pub minimap_feature_count: usize,
    pub minimap_area_count: usize,
    pub minimap_marker_count: usize,
    pub minimap_ring_count: usize,
    pub minimap_layer_state: String,
    pub minimap_visible_area_count: usize,
    pub minimap_visible_marker_count: usize,
    pub minimap_visible_ring_count: usize,
    pub minimap_navigation_count: u32,
    pub last_minimap_navigation: String,
    pub minimap_viewport_world_rect: String,
    pub selected_asset_label: String,
    pub asset_vault_record_count: usize,
    pub asset_vault_usable_record_count: usize,
    pub asset_vault_sources: String,
    pub asset_vault_manifests: String,
}

impl EditorShellRuntime {
    #[cfg(test)]
    pub fn new(width: u32, height: u32) -> Result<Self, EngineError> {
        let report = default_scene_report_for_tests()?;
        Self::new_with_world_scene_report(width as f32, height as f32, &report)
    }

    pub fn new_with_world_scene_report(
        width: f32,
        height: f32,
        scene_report: &EditorAssetSceneReport,
    ) -> Result<Self, EngineError> {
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
        let asset_vault = AssetVaultCatalog::load_default_cached()?;
        let asset_entries = build_asset_entries(&asset_vault)?;
        let minimap = EditorMinimapModel::from_scene_report(scene_report)?;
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
            asset_entries,
            asset_vault_record_count: asset_vault.record_count(),
            asset_vault_usable_record_count: asset_vault.usable_record_count(),
            asset_vault_sources: asset_vault.download_source_summary_line(),
            asset_vault_manifests: asset_vault.manifest_summary_line(),
            world_scene_primitives: scene_report.triangle_count as u32,
            minimap,
            minimap_layers: MinimapLayerVisibility::default(),
            minimap_navigation_count: 0,
            last_minimap_navigation_xz: None,
        })
    }

    pub fn rebuild_for_size(&mut self, width: f32, height: f32) -> Result<(), EngineError> {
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
        let width = self.plan.settings.viewport_width;
        let height = self.plan.settings.viewport_height;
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

    fn selected_asset_entry(&self) -> &AssetEntry {
        &self.asset_entries[self.selected_asset.min(self.asset_entries.len() - 1)]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MinimapLayerVisibility {
    areas: bool,
    markers: bool,
    rings: bool,
}

impl Default for MinimapLayerVisibility {
    fn default() -> Self {
        Self {
            areas: true,
            markers: true,
            rings: true,
        }
    }
}

impl MinimapLayerVisibility {
    fn summary(self) -> String {
        format!(
            "areas={};markers={};rings={}",
            self.areas, self.markers, self.rings
        )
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

#[derive(Debug, Clone)]
struct AssetEntry {
    label: String,
    icon: AssetIcon,
    source: String,
    relative_path: String,
}

fn build_asset_entries(catalog: &AssetVaultCatalog) -> Result<Vec<AssetEntry>, EngineError> {
    let entries = catalog
        .editor_palette_records(96)
        .into_iter()
        .map(|record| AssetEntry {
            label: asset_label(record),
            icon: icon_for_asset(record),
            source: record.source.clone(),
            relative_path: record.relative_path.clone(),
        })
        .collect::<Vec<_>>();
    if entries.is_empty() {
        return invalid_shell_runtime(
            "asset_catalog",
            format!(
                "vault has {} records but no editor-usable FBX/OBJ/glTF/image assets",
                catalog.record_count()
            ),
        );
    }
    Ok(entries)
}

fn asset_label(record: &AssetVaultRecord) -> String {
    format!("{} {}", record.source, record.file_stem())
}

fn icon_for_asset(record: &AssetVaultRecord) -> AssetIcon {
    let key = format!(
        "{} {} {} {}",
        record.source, record.asset_id, record.title, record.relative_path
    )
    .to_ascii_lowercase();
    if key.contains("wizard") || key.contains("mage") || key.contains("magic") {
        AssetIcon::Wizard
    } else if key.contains("knight")
        || key.contains("character")
        || key.contains("unit")
        || key.contains("warrior")
    {
        AssetIcon::Knight
    } else if key.contains("fire") || key.contains("torch") || key.contains("candle") {
        AssetIcon::Fire
    } else if key.contains("rune") || key.contains("spell") {
        AssetIcon::Rune
    } else if key.contains("tomb") || key.contains("grave") || key.contains("skull") {
        AssetIcon::Tombstone
    } else if key.contains("tree") || key.contains("bush") || key.contains("leaf") {
        AssetIcon::Tree
    } else if key.contains("rock") || key.contains("stone") || key.contains("cliff") {
        AssetIcon::Rocks
    } else {
        AssetIcon::Tower
    }
}

fn compact_asset_label(label: &str) -> String {
    const MAX_CHARS: usize = 18;
    if label.chars().count() <= MAX_CHARS {
        label.to_string()
    } else {
        let mut compact = label.chars().take(MAX_CHARS - 3).collect::<String>();
        compact.push_str("...");
        compact
    }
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
fn default_scene_report_for_tests() -> Result<EditorAssetSceneReport, EngineError> {
    static REPORT: std::sync::OnceLock<EditorAssetSceneReport> = std::sync::OnceLock::new();
    if let Some(report) = REPORT.get() {
        return Ok(report.clone());
    }
    let loaded = litd_editor::asset_scene::load_default_editor_world_asset_scene()?;
    let report = loaded.report;
    if REPORT.set(report.clone()).is_err() {
        return Ok(REPORT
            .get()
            .expect("default scene report was initialized by a racing test")
            .clone());
    }
    Ok(report)
}

#[cfg(test)]
fn empty_minimap_scene_report_for_tests() -> Result<EditorAssetSceneReport, EngineError> {
    let mut report = default_scene_report_for_tests()?;
    report.world_map = litd_editor::asset_scene::EditorWorldMapReport::new(
        report.world_map.source_kind.clone(),
        report.world_map.bounds_min,
        report.world_map.bounds_max,
        report.world_map.outline.clone(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )?;
    Ok(report)
}

#[cfg(test)]
#[path = "main_editor_ui_tests.rs"]
mod tests;
