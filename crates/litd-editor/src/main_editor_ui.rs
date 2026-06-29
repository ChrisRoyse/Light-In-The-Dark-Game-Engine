use egui::Color32;
use litd_editor::asset_scene::{EditorAssetSceneReport, EditorFoliageReport};
use litd_editor::asset_vault::AssetVaultCatalog;
use litd_editor::play::{PlayCameraRig, PlaySession};
use litd_editor::shell::{
    DockPanelKind, EditorMode, EditorShellPlan, WorldViewCameraControlInput,
    apply_world_view_camera_control as apply_shell_camera_control, build_editor_shell_plan,
    persist_shell_state, pop_out_panel, reattach_panel, rect_summary, restore_shell_state,
    set_world_view_camera_target_xz as shell_set_world_view_camera_target_xz, switch_editor_mode,
};
use litd_engine::{
    EngineError,
    math::Vec2 as EngineVec2,
    render::{
        editor_world::EditorWorldCameraState,
        ui::{UiRect, UiRenderSettings},
    },
};

use crate::main_editor_thumbnails::ThumbnailCache;

#[path = "main_editor_ai_coauthor.rs"]
mod main_editor_ai_coauthor;
#[path = "main_editor_asset_entries.rs"]
mod main_editor_asset_entries;
#[path = "main_editor_build.rs"]
mod main_editor_build;
#[path = "main_editor_camera_navigation.rs"]
mod main_editor_camera_navigation;
#[path = "main_editor_content_browser.rs"]
mod main_editor_content_browser;
#[path = "main_editor_evidence.rs"]
mod main_editor_evidence;
#[path = "main_editor_foliage_authoring.rs"]
mod main_editor_foliage_authoring;
#[path = "main_editor_frame.rs"]
mod main_editor_frame;
#[path = "main_editor_minimap.rs"]
mod main_editor_minimap;
#[path = "main_editor_model_previewer.rs"]
mod main_editor_model_previewer;
#[path = "main_editor_panels.rs"]
mod main_editor_panels;
#[path = "main_editor_persistence.rs"]
mod main_editor_persistence;
#[path = "main_editor_play.rs"]
mod main_editor_play;
#[path = "main_editor_status.rs"]
mod main_editor_status;
#[path = "main_editor_top_bar.rs"]
mod main_editor_top_bar;
#[path = "main_editor_world_layers.rs"]
mod main_editor_world_layers;

use main_editor_ai_coauthor::AiCoAuthorRuntime;
use main_editor_asset_entries::{AssetEntry, build_asset_entries};
pub use main_editor_evidence::{
    format_shell_stats, logical_surface_size_from_physical, validate_pixels_per_point,
};
use main_editor_foliage_authoring::FoliageBrushUiState;
use main_editor_minimap::EditorMinimapModel;
use main_editor_persistence::ShellStateStore;
use main_editor_world_layers::WorldLayerVisibility;

const PANEL_BG: Color32 = Color32::from_rgb(18, 24, 35);
const PANEL_BG_SOFT: Color32 = Color32::from_rgb(32, 42, 58);
const GOLD: Color32 = Color32::from_rgb(222, 179, 98);
const GOLD_DEEP: Color32 = Color32::from_rgb(123, 91, 45);
const TEXT: Color32 = Color32::from_rgb(236, 232, 214);
const TEXT_DIM: Color32 = Color32::from_rgb(161, 170, 181);
const GOOD: Color32 = Color32::from_rgb(87, 206, 117);
const ERROR: Color32 = Color32::from_rgb(241, 116, 116);

#[derive(Debug, Clone)]
pub struct EditorShellRuntime {
    plan: EditorShellPlan,
    shell_state: ShellStateStore,
    mode_switch_count: u32,
    inspector_popout_count: u32,
    inspector_reattach_count: u32,
    brush_radius: f32,
    falloff: f32,
    scale_min: f32,
    scale_max: f32,
    density: f32,
    placement: PlacementMode,
    ai_coauthor: AiCoAuthorRuntime,
    selected_asset: usize,
    asset_entries: Vec<AssetEntry>,
    thumbnail_cache: ThumbnailCache,
    play_camera_rig: PlayCameraRig,
    play_session: Option<PlaySession>,
    saved_edit_snapshot: Option<main_editor_play::PlayEditSnapshot>,
    play_transition_count: u32,
    play_rig_switch_count: u32,
    asset_vault_record_count: usize,
    asset_vault_usable_record_count: usize,
    asset_vault_sources: String,
    asset_vault_record_types: String,
    asset_vault_asset_types: String,
    asset_vault_licenses: String,
    asset_vault_download_bytes_on_disk: u64,
    asset_vault_extraction_bytes_on_disk: u64,
    asset_vault_issue1242_p0_status: &'static str,
    asset_vault_manifests: String,
    world_scene_primitives: u32,
    foliage: Option<EditorFoliageReport>,
    foliage_brush: FoliageBrushUiState,
    minimap: EditorMinimapModel,
    minimap_layers: MinimapLayerVisibility,
    world_layers: WorldLayerVisibility,
    world_scene_reload_count: u32,
    minimap_navigation_count: u32,
    last_minimap_navigation_xz: Option<[f32; 2]>,
    model_previewer: Option<litd_editor::asset_previewer::ModelPreviewRuntime>,
    model_previewer_error: String,
    model_previewer_load_count: u32,
    map_build_status: String,
    map_build_operation_count: u32,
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
    pub status_health: String,
    pub status_message: String,
    pub status_error_count: u32,
    pub camera: String,
    pub play_state: String,
    pub play_camera_rig: String,
    pub play_session: String,
    pub saved_edit_snapshot: String,
    pub play_transition_count: u32,
    pub play_rig_switch_count: u32,
    pub selected_asset_index: usize,
    pub asset_thumbnail_count: usize,
    pub asset_thumbnail_warm_target_count: usize,
    pub asset_thumbnail_loaded_count: usize,
    pub asset_thumbnail_error_count: usize,
    pub selected_asset_thumbnail: String,
    pub reference_images: String,
    pub mode_switch_count: u32,
    pub inspector_docked: bool,
    pub inspector_popout_count: u32,
    pub inspector_reattach_count: u32,
    pub operational_control_count: u32,
    pub world_scene_primitives: u32,
    pub foliage: Option<EditorFoliageReport>,
    pub foliage_brush_action_count: u32,
    pub foliage_brush_last_action: String,
    pub world_layer_state: String,
    pub world_terrain_visible: bool,
    pub world_foliage_visible: bool,
    pub world_doodads_visible: bool,
    pub world_units_visible: bool,
    pub world_water_visible: bool,
    pub world_blight_visible: bool,
    pub world_shadows_visible: bool,
    pub world_lighting_visible: bool,
    pub world_weather_visible: bool,
    pub world_sky_visible: bool,
    pub world_fog_effects_visible: bool,
    pub world_grid_visible: bool,
    pub world_camera_bounds_visible: bool,
    pub world_pathing_ground_visible: bool,
    pub world_pathing_naval_visible: bool,
    pub world_regions_visible: bool,
    pub world_camera_objects_visible: bool,
    pub world_info_display_visible: bool,
    pub world_letterbox_mode: bool,
    pub world_lock_to_game_camera: bool,
    pub world_scene_reload_count: u32,
    pub minimap_source_id: String,
    pub minimap_source_path: String,
    pub minimap_source_kind: String,
    pub minimap_world_bounds: String,
    pub minimap_feature_count: usize,
    pub minimap_area_count: usize,
    pub minimap_marker_count: usize,
    pub minimap_ed11_rift_beacon_marker_count: usize,
    pub minimap_ed11_depth_fog_card_marker_count: usize,
    pub minimap_ed11_selection_halo_marker_count: usize,
    pub minimap_ed11_foliage_patch_marker_count: usize,
    pub minimap_ed11_branch_fissure_area_count: usize,
    pub minimap_ring_count: usize,
    pub minimap_layer_state: String,
    pub minimap_visible_area_count: usize,
    pub minimap_visible_marker_count: usize,
    pub minimap_visible_ring_count: usize,
    pub minimap_navigation_count: u32,
    pub last_minimap_navigation: String,
    pub minimap_viewport_world_rect: String,
    pub selected_asset_label: String,
    pub selected_asset_source: String,
    pub selected_asset_id: String,
    pub selected_asset_type: String,
    pub selected_asset_title: String,
    pub selected_asset_license: String,
    pub selected_asset_license_url: String,
    pub selected_asset_source_url: String,
    pub selected_asset_relative_path: String,
    pub selected_asset_bytes_on_disk: u64,
    pub selected_asset_sha256: String,
    pub selected_asset_status: String,
    pub asset_vault_record_count: usize,
    pub asset_vault_usable_record_count: usize,
    pub asset_vault_sources: String,
    pub asset_vault_record_types: String,
    pub asset_vault_asset_types: String,
    pub asset_vault_licenses: String,
    pub asset_vault_download_bytes_on_disk: u64,
    pub asset_vault_extraction_bytes_on_disk: u64,
    pub asset_vault_issue1242_p0_status: &'static str,
    pub asset_vault_manifests: String,
    pub state_path: String,
    pub state_loaded_from_disk: bool,
    pub state_save_count: u32,
    pub map_build_status: String,
    pub map_build_operation_count: u32,
    pub ai_coauthor_state: String,
    pub ai_coauthor_store: String,
    pub ai_coauthor_aster: String,
    pub ai_coauthor_last_error: String,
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
        let mut shell_state = ShellStateStore::from_env()?;
        let base = build_editor_shell_plan(UiRenderSettings {
            viewport_width: width,
            viewport_height: height,
        })?;
        let plan = shell_state.load_or_initialize(base.settings, base)?;
        let asset_vault = AssetVaultCatalog::load_default_cached()?;
        let asset_vault_coverage = asset_vault.coverage_summary()?;
        let asset_entries = build_asset_entries(&asset_vault)?;
        let selected_asset =
            main_editor_asset_entries::default_model_preview_asset_index(&asset_entries)?;
        let minimap = EditorMinimapModel::from_scene_report(scene_report)?;
        let world_layers = shell_state.world_layers();
        let play_camera_rig = shell_state.play_camera_rig();
        let mut runtime = Self {
            plan,
            shell_state,
            mode_switch_count: 0,
            inspector_popout_count: 0,
            inspector_reattach_count: 0,
            brush_radius: 64.0,
            falloff: 0.5,
            scale_min: 0.8,
            scale_max: 1.2,
            density: 50.0,
            placement: PlacementMode::RandomRotation,
            ai_coauthor: AiCoAuthorRuntime::from_env()?,
            selected_asset,
            asset_entries,
            thumbnail_cache: ThumbnailCache::default(),
            play_camera_rig,
            play_session: None,
            saved_edit_snapshot: None,
            play_transition_count: 0,
            play_rig_switch_count: 0,
            asset_vault_record_count: asset_vault.record_count(),
            asset_vault_usable_record_count: asset_vault.usable_record_count(),
            asset_vault_sources: asset_vault.download_source_summary_line(),
            asset_vault_record_types: asset_vault_coverage.record_types,
            asset_vault_asset_types: asset_vault_coverage.asset_types,
            asset_vault_licenses: asset_vault_coverage.licenses,
            asset_vault_download_bytes_on_disk: asset_vault_coverage.download_bytes_on_disk,
            asset_vault_extraction_bytes_on_disk: asset_vault_coverage.extraction_bytes_on_disk,
            asset_vault_issue1242_p0_status: asset_vault_coverage.issue1242_p0_status,
            asset_vault_manifests: asset_vault.manifest_summary_line(),
            world_scene_primitives: scene_report.triangle_count as u32,
            foliage: scene_report.foliage.clone(),
            foliage_brush: FoliageBrushUiState::from_env()?,
            minimap,
            minimap_layers: MinimapLayerVisibility::default(),
            world_layers,
            world_scene_reload_count: 0,
            minimap_navigation_count: 0,
            last_minimap_navigation_xz: None,
            model_previewer: None,
            model_previewer_error: String::new(),
            model_previewer_load_count: 0,
            map_build_status: "idle".to_string(),
            map_build_operation_count: 0,
        };
        runtime.refresh_model_previewer();
        Ok(runtime)
    }

    pub fn rebuild_for_size(&mut self, width: f32, height: f32) -> Result<(), EngineError> {
        let mut persisted_plan = self.plan.clone();
        if let Some(snapshot) = self.saved_edit_snapshot {
            persisted_plan.viewport.camera = snapshot.camera;
        }
        let persistence = persist_shell_state(&persisted_plan)?;
        let play_camera = self
            .play_session
            .as_ref()
            .map(|_| self.plan.viewport.camera);
        self.plan = restore_shell_state(
            UiRenderSettings {
                viewport_width: width,
                viewport_height: height,
            },
            &persistence,
        )?;
        if let Some(camera) = play_camera {
            self.plan.viewport.camera = camera;
            self.plan.validate()?;
        } else {
            self.shell_state.save_plan(&self.plan)?;
        }
        Ok(())
    }

    pub fn switch_mode(&mut self, mode: EditorMode) -> Result<(), EngineError> {
        if mode != self.plan.active_mode {
            self.plan = switch_editor_mode(&self.plan, mode)?;
            self.mode_switch_count += 1;
            self.shell_state.save_plan(&self.plan)?;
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
        self.shell_state.save_plan(&self.plan)?;
        Ok(())
    }

    pub fn reattach_inspector(&mut self) -> Result<(), EngineError> {
        if self.inspector_docked() {
            return Ok(());
        }
        self.plan = reattach_panel(&self.plan, DockPanelKind::RightInspector)?;
        self.inspector_reattach_count += 1;
        self.shell_state.save_plan(&self.plan)?;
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

    pub(super) fn apply_world_view_camera_control(
        &mut self,
        input: WorldViewCameraControlInput,
    ) -> Result<bool, EngineError> {
        if !input.has_motion() {
            return Ok(false);
        }
        let before = self.plan.viewport.camera;
        let next = apply_shell_camera_control(before, self.plan.viewport.world_bounds, input)?;
        if next == before {
            return Ok(false);
        }
        self.plan.viewport.camera = next;
        self.plan.validate()?;
        self.shell_state.save_plan(&self.plan)?;
        Ok(true)
    }

    pub(super) fn set_world_view_camera_target_xz(
        &mut self,
        target_xz: [f32; 2],
    ) -> Result<(), EngineError> {
        let next = shell_set_world_view_camera_target_xz(
            self.plan.viewport.camera,
            self.plan.viewport.world_bounds,
            target_xz,
        )?;
        self.plan.viewport.camera = next;
        self.plan.validate()?;
        self.shell_state.save_plan(&self.plan)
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
        7 + self.plan.mode_tabs.len() as u32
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
