use super::*;
#[path = "main_editor_foliage_stats.rs"]
mod main_editor_foliage_stats;

use litd_engine::render::editor_world::EditorViewportRect;
use main_editor_foliage_stats::FoliageShellStats;

impl EditorShellRuntime {
    #[cfg(test)]
    pub fn evidence(&self) -> EditorShellRuntimeEvidence {
        self.evidence_for_render_target(
            self.plan.settings.viewport_width.round().max(1.0) as u32,
            self.plan.settings.viewport_height.round().max(1.0) as u32,
            1.0,
        )
        .expect("shell evidence for an existing validated plan must stay valid")
    }

    pub fn evidence_for_render_target(
        &self,
        physical_width: u32,
        physical_height: u32,
        pixels_per_point: f32,
    ) -> Result<EditorShellRuntimeEvidence, EngineError> {
        validate_pixels_per_point(pixels_per_point)?;
        let minimap = self.panel_rect(DockPanelKind::Minimap);
        let status = self.panel_rect(DockPanelKind::StatusStrip);
        let viewport_capture =
            self.viewport_rect_for_surface(physical_width, physical_height, pixels_per_point)?;
        let camera = self.plan.viewport.camera;
        let viewport_aspect =
            (self.plan.viewport.rect_px.size().x / self.plan.viewport.rect_px.size().y).max(0.1);
        let selected_asset = self.selected_asset_entry();
        let status_summary = self.status_summary();
        let ai_coauthor = self.ai_coauthor_evidence();
        Ok(EditorShellRuntimeEvidence {
            frontend_kind: "egui_wgpu_operational_editor",
            layout_units: "egui_points",
            logical_surface_size: format!(
                "{:.1}x{:.1}",
                self.plan.settings.viewport_width, self.plan.settings.viewport_height
            ),
            physical_surface_size: format!("{physical_width}x{physical_height}"),
            pixels_per_point,
            active_mode: self.plan.active_mode,
            mode_tabs: self.plan.mode_tab_summary(),
            active_inspector_title: self.plan.active_inspector.title.clone(),
            active_inspector_tool_id: self.plan.active_inspector.tool_id.clone(),
            dock_panel_count: self.plan.dock_panels.len(),
            dock_panels: self.plan.dock_panel_summary(),
            dock_panels_physical: self.physical_dock_panel_summary(pixels_per_point)?,
            viewport_rect: rect_summary(self.plan.viewport.rect_px),
            viewport_rect_physical: physical_rect_summary(
                self.plan.viewport.rect_px,
                pixels_per_point,
            )?,
            viewport_capture_region: format!(
                "{},{},{}x{}",
                viewport_capture.x,
                viewport_capture.y,
                viewport_capture.width,
                viewport_capture.height
            ),
            minimap_rect: minimap.map(rect_summary).unwrap_or_default(),
            minimap_rect_physical: minimap
                .map(|rect| physical_rect_summary(rect, pixels_per_point))
                .transpose()?
                .unwrap_or_default(),
            status_rect: status.map(rect_summary).unwrap_or_default(),
            status_rect_physical: status
                .map(|rect| physical_rect_summary(rect, pixels_per_point))
                .transpose()?
                .unwrap_or_default(),
            status_health: status_summary.health.to_string(),
            status_message: status_summary.message,
            status_error_count: status_summary.error_count,
            camera: format!(
                "target={:.1},{:.1},{:.1};distance={:.1};yaw={:.1};pitch={:.1}",
                camera.target_world.x,
                camera.target_world.y,
                camera.target_world.z,
                camera.distance,
                camera.yaw_degrees,
                camera.pitch_degrees,
            ),
            play_state: self.play_state_label().to_string(),
            play_camera_rig: main_editor_play::play_camera_rig_label(self.play_camera_rig())
                .to_string(),
            play_session: self.play_session_summary(),
            saved_edit_snapshot: self.saved_edit_snapshot_summary(),
            play_transition_count: self.play_transition_count,
            play_rig_switch_count: self.play_rig_switch_count,
            selected_asset_index: self.selected_asset_index(),
            asset_thumbnail_count: self.asset_entries.len(),
            asset_thumbnail_warm_target_count:
                main_editor_content_browser::CONTENT_BROWSER_THUMBNAIL_WARM_TARGET,
            asset_thumbnail_loaded_count: self.thumbnail_cache.loaded_count(),
            asset_thumbnail_error_count: self.thumbnail_cache.error_count(),
            selected_asset_thumbnail: self
                .selected_asset_entry()
                .thumbnail
                .relative_path()
                .to_string(),
            reference_images: self.plan.reference_image_list(),
            mode_switch_count: self.mode_switch_count,
            inspector_docked: self.inspector_docked(),
            inspector_popout_count: self.inspector_popout_count,
            inspector_reattach_count: self.inspector_reattach_count,
            operational_control_count: self.operational_control_count(),
            world_scene_primitives: self.world_scene_primitives,
            foliage: self.foliage.clone(),
            foliage_brush_action_count: self.foliage_brush_action_count(),
            foliage_brush_last_action: self.foliage_brush_last_action().to_string(),
            world_layer_state: self.world_layers.summary(),
            world_terrain_visible: self.world_layers.terrain,
            world_foliage_visible: self.world_layers.foliage,
            world_doodads_visible: self.world_layers.doodads,
            world_units_visible: self.world_layers.units,
            world_water_visible: self.world_layers.water,
            world_blight_visible: self.world_layers.blight,
            world_shadows_visible: self.world_layers.shadows,
            world_lighting_visible: self.world_layers.lighting,
            world_weather_visible: self.world_layers.weather,
            world_sky_visible: self.world_layers.sky,
            world_fog_effects_visible: self.world_layers.fog_effects,
            world_grid_visible: self.world_layers.grid,
            world_camera_bounds_visible: self.world_layers.camera_bounds,
            world_pathing_ground_visible: self.world_layers.pathing_ground,
            world_pathing_naval_visible: self.world_layers.pathing_naval,
            world_regions_visible: self.world_layers.regions,
            world_camera_objects_visible: self.world_layers.camera_objects,
            world_info_display_visible: self.world_layers.info_display,
            world_letterbox_mode: self.world_layers.letterbox_mode,
            world_lock_to_game_camera: self.world_layers.lock_to_game_camera,
            world_scene_reload_count: self.world_scene_reload_count,
            minimap_source_id: self.minimap.source_id().to_string(),
            minimap_source_path: self.minimap.source_path().to_string(),
            minimap_source_kind: self.minimap.source_kind().to_string(),
            minimap_world_bounds: self.minimap.world_bounds_summary(),
            minimap_feature_count: self.minimap.feature_count(),
            minimap_area_count: self.minimap.area_count(),
            minimap_marker_count: self.minimap.marker_count(),
            minimap_ed11_rift_beacon_marker_count: self
                .minimap
                .marker_count_by_kind("ed11_blue_rift_beacon")
                + self.minimap.marker_count_by_kind("ed11_lava_rift_beacon"),
            minimap_ed11_depth_fog_card_marker_count: self
                .minimap
                .marker_count_by_kind("ed11_depth_fog_card"),
            minimap_ed11_selection_halo_marker_count: self
                .minimap
                .marker_count_by_kind("ed11_selection_halo"),
            minimap_ed11_foliage_patch_marker_count: self
                .minimap
                .marker_count_by_kind("ed11_foliage_patch"),
            minimap_ed11_branch_fissure_area_count: self
                .minimap
                .area_count_by_kind("ed11_blue_branch_fissure")
                + self.minimap.area_count_by_kind("ed11_lava_branch_fissure"),
            minimap_ring_count: self.minimap.ring_count(),
            minimap_layer_state: self.minimap_layers.summary(),
            minimap_visible_area_count: if self.minimap_layers.areas {
                self.minimap.area_count()
            } else {
                0
            },
            minimap_visible_marker_count: if self.minimap_layers.markers {
                self.minimap.marker_count()
            } else {
                0
            },
            minimap_visible_ring_count: if self.minimap_layers.rings {
                self.minimap.ring_count()
            } else {
                0
            },
            minimap_navigation_count: self.minimap_navigation_count,
            last_minimap_navigation: self
                .last_minimap_navigation_xz
                .map(|xz| format!("{:.1},{:.1}", xz[0], xz[1]))
                .unwrap_or_else(|| "none".to_string()),
            minimap_viewport_world_rect: self.minimap.viewport_world_rect_summary(
                [camera.target_world.x, camera.target_world.z],
                camera.distance,
                viewport_aspect,
            )?,
            selected_asset_label: selected_asset.label.clone(),
            selected_asset_source: selected_asset.source.clone(),
            selected_asset_id: selected_asset.asset_id.clone(),
            selected_asset_type: selected_asset.asset_type.clone(),
            selected_asset_title: selected_asset.title.clone(),
            selected_asset_license: selected_asset.license.clone(),
            selected_asset_license_url: selected_asset.license_url.clone(),
            selected_asset_source_url: selected_asset.source_url.clone(),
            selected_asset_relative_path: selected_asset.relative_path.clone(),
            selected_asset_bytes_on_disk: selected_asset.bytes_on_disk,
            selected_asset_sha256: selected_asset.sha256.clone(),
            selected_asset_status: selected_asset.status.clone(),
            asset_vault_record_count: self.asset_vault_record_count,
            asset_vault_usable_record_count: self.asset_vault_usable_record_count,
            asset_vault_sources: self.asset_vault_sources.clone(),
            asset_vault_record_types: self.asset_vault_record_types.clone(),
            asset_vault_asset_types: self.asset_vault_asset_types.clone(),
            asset_vault_licenses: self.asset_vault_licenses.clone(),
            asset_vault_download_bytes_on_disk: self.asset_vault_download_bytes_on_disk,
            asset_vault_extraction_bytes_on_disk: self.asset_vault_extraction_bytes_on_disk,
            asset_vault_issue1242_p0_status: self.asset_vault_issue1242_p0_status,
            asset_vault_manifests: self.asset_vault_manifests.clone(),
            state_path: self.shell_state.path_display(),
            state_loaded_from_disk: self.shell_state.loaded_from_disk(),
            state_save_count: self.shell_state.save_count(),
            map_build_status: self.map_build_status().to_string(),
            map_build_operation_count: self.map_build_operation_count,
            ai_coauthor_state: ai_coauthor.state_summary,
            ai_coauthor_store: ai_coauthor.store_summary,
            ai_coauthor_aster: ai_coauthor.aster_summary,
            ai_coauthor_last_error: ai_coauthor.last_error,
        })
    }

    pub fn viewport_rect_for_surface(
        &self,
        surface_width: u32,
        surface_height: u32,
        pixels_per_point: f32,
    ) -> Result<EditorViewportRect, EngineError> {
        validate_pixels_per_point(pixels_per_point)?;
        let rect = scale_rect(self.plan.viewport.rect_px, pixels_per_point)?;
        EditorViewportRect::from_float_bounds(
            rect.min.x,
            rect.min.y,
            rect.max.x,
            rect.max.y,
            surface_width,
            surface_height,
        )
    }

    fn physical_dock_panel_summary(&self, pixels_per_point: f32) -> Result<String, EngineError> {
        validate_pixels_per_point(pixels_per_point)?;
        self.plan
            .dock_panels
            .iter()
            .map(|panel| {
                Ok(format!(
                    "{:?}:{}",
                    panel.kind,
                    physical_rect_summary(panel.rect_px, pixels_per_point)?
                ))
            })
            .collect::<Result<Vec<_>, EngineError>>()
            .map(|panels| panels.join("|"))
    }
}

pub fn format_shell_stats(evidence: &EditorShellRuntimeEvidence) -> String {
    let foliage = FoliageShellStats::from(evidence.foliage.as_ref());
    format!(
        "shell_frontend={}\n\
         shell_layout_units={}\n\
         shell_logical_surface_size={}\n\
         shell_physical_surface_size={}\n\
         shell_pixels_per_point={:.3}\n\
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
         shell_foliage_config_present={}\n\
         shell_foliage_config_id={}\n\
         shell_foliage_tileset_id={}\n\
         shell_foliage_config_source_path={}\n\
         shell_foliage_config_sha256={}\n\
         shell_foliage_brush_state_present={}\n\
         shell_foliage_brush_state_path={}\n\
         shell_foliage_brush_state_sha256={}\n\
         shell_foliage_brush_stamp_count={}\n\
         shell_foliage_brush_add_stamp_count={}\n\
         shell_foliage_brush_erase_stamp_count={}\n\
         shell_foliage_brush_added_patch_count={}\n\
         shell_foliage_brush_erased_patch_count={}\n\
         shell_foliage_schema_version={}\n\
         shell_foliage_source_issue={}\n\
         shell_foliage_prototype_count={}\n\
         shell_foliage_patch_count={}\n\
         shell_foliage_target_clump_count={}\n\
         shell_foliage_placed_clump_count={}\n\
         shell_foliage_index_count={}\n\
         shell_foliage_density_scale={:.3}\n\
         shell_foliage_gpu_instancing_required={}\n\
         shell_foliage_render_modes={}\n\
         shell_foliage_cull_range={}\n\
         shell_foliage_brush_action_count={}\n\
         shell_foliage_brush_last_action={}\n\
         shell_world_layer_state={}\n\
         shell_world_terrain_visible={}\n\
         shell_world_foliage_visible={}\n\
         shell_world_doodads_visible={}\n\
         shell_world_units_visible={}\n\
         shell_world_water_visible={}\n\
         shell_world_blight_visible={}\n\
         shell_world_shadows_visible={}\n\
         shell_world_lighting_visible={}\n\
         shell_world_weather_visible={}\n\
         shell_world_sky_visible={}\n\
         shell_world_fog_effects_visible={}\n\
         shell_world_grid_visible={}\n\
         shell_world_camera_bounds_visible={}\n\
         shell_world_pathing_ground_visible={}\n\
         shell_world_pathing_naval_visible={}\n\
         shell_world_regions_visible={}\n\
         shell_world_camera_objects_visible={}\n\
         shell_world_info_display_visible={}\n\
         shell_world_letterbox_mode={}\n\
         shell_world_lock_to_game_camera={}\n\
         shell_world_scene_reload_count={}\n\
         shell_minimap_source_id={}\n\
         shell_minimap_source_path={}\n\
         shell_minimap_source_kind={}\n\
         shell_minimap_world_bounds={}\n\
         shell_minimap_feature_count={}\n\
         shell_minimap_area_count={}\n\
         shell_minimap_marker_count={}\n\
         shell_minimap_ed11_rift_beacon_marker_count={}\n\
         shell_minimap_ed11_depth_fog_card_marker_count={}\n\
         shell_minimap_ed11_selection_halo_marker_count={}\n\
         shell_minimap_ed11_foliage_patch_marker_count={}\n\
         shell_minimap_ed11_branch_fissure_area_count={}\n\
         shell_minimap_ring_count={}\n\
         shell_minimap_layer_state={}\n\
         shell_minimap_visible_area_count={}\n\
         shell_minimap_visible_marker_count={}\n\
         shell_minimap_visible_ring_count={}\n\
         shell_minimap_navigation_count={}\n\
         shell_last_minimap_navigation={}\n\
         shell_minimap_viewport_world_rect={}\n\
         shell_selected_asset={}\n\
         shell_selected_asset_source={}\n\
         shell_selected_asset_id={}\n\
         shell_selected_asset_type={}\n\
         shell_selected_asset_title={}\n\
         shell_selected_asset_license={}\n\
         shell_selected_asset_license_url={}\n\
         shell_selected_asset_source_url={}\n\
         shell_selected_asset_relative_path={}\n\
         shell_selected_asset_bytes_on_disk={}\n\
         shell_selected_asset_sha256={}\n\
         shell_selected_asset_status={}\n\
         shell_asset_vault_record_count={}\n\
         shell_asset_vault_usable_record_count={}\n\
         shell_asset_vault_sources={}\n\
         shell_asset_vault_record_types={}\n\
         shell_asset_vault_asset_types={}\n\
         shell_asset_vault_licenses={}\n\
         shell_asset_vault_download_bytes_on_disk={}\n\
         shell_asset_vault_extraction_bytes_on_disk={}\n\
         shell_asset_vault_issue1242_p0_status={}\n\
         shell_asset_vault_manifests={}\n\
         shell_state_path={}\n\
         shell_state_loaded_from_disk={}\n\
         shell_state_save_count={}\n\
         shell_map_build_status={}\n\
         shell_map_build_operation_count={}\n\
         shell_ai_coauthor_state={}\n\
         shell_ai_coauthor_store={}\n\
         shell_ai_coauthor_aster={}\n\
         shell_ai_coauthor_last_error={}\n\
         shell_dock_panel_count={}\n\
         shell_dock_panels={}\n\
         shell_dock_panels_physical={}\n\
         shell_viewport_rect={}\n\
         shell_viewport_rect_physical={}\n\
         shell_viewport_capture_region={}\n\
         shell_minimap_rect={}\n\
         shell_minimap_rect_physical={}\n\
         shell_status_rect={}\n\
         shell_status_rect_physical={}\n\
         shell_status_health={}\n\
         shell_status_message={}\n\
         shell_status_error_count={}\n\
         shell_camera={}\n\
         shell_play_state={}\n\
         shell_play_camera_rig={}\n\
         shell_play_session={}\n\
         shell_saved_edit_snapshot={}\n\
         shell_play_transition_count={}\n\
         shell_play_rig_switch_count={}\n\
         shell_selected_asset_index={}\n\
         shell_asset_thumbnail_count={}\n\
         shell_asset_thumbnail_warm_target_count={}\n\
         shell_asset_thumbnail_loaded_count={}\n\
         shell_asset_thumbnail_error_count={}\n\
         shell_selected_asset_thumbnail={}\n\
         shell_reference_images={}\n",
        evidence.frontend_kind,
        evidence.layout_units,
        evidence.logical_surface_size,
        evidence.physical_surface_size,
        evidence.pixels_per_point,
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
        foliage.present,
        foliage.config_id,
        foliage.tileset_id,
        foliage.source_relative_path,
        foliage.source_sha256,
        foliage.brush_state_present,
        foliage.brush_state_source_path,
        foliage.brush_state_sha256,
        foliage.brush_stamp_count,
        foliage.brush_add_stamp_count,
        foliage.brush_erase_stamp_count,
        foliage.brush_added_patch_count,
        foliage.brush_erased_patch_count,
        foliage.schema_version,
        foliage.source_issue,
        foliage.prototype_count,
        foliage.patch_count,
        foliage.target_clump_count,
        foliage.placed_clump_count,
        foliage.foliage_index_count,
        foliage.density_scale,
        foliage.gpu_instancing_required,
        foliage.render_mode_summary,
        foliage.cull_range_summary,
        evidence.foliage_brush_action_count,
        evidence.foliage_brush_last_action,
        evidence.world_layer_state,
        evidence.world_terrain_visible,
        evidence.world_foliage_visible,
        evidence.world_doodads_visible,
        evidence.world_units_visible,
        evidence.world_water_visible,
        evidence.world_blight_visible,
        evidence.world_shadows_visible,
        evidence.world_lighting_visible,
        evidence.world_weather_visible,
        evidence.world_sky_visible,
        evidence.world_fog_effects_visible,
        evidence.world_grid_visible,
        evidence.world_camera_bounds_visible,
        evidence.world_pathing_ground_visible,
        evidence.world_pathing_naval_visible,
        evidence.world_regions_visible,
        evidence.world_camera_objects_visible,
        evidence.world_info_display_visible,
        evidence.world_letterbox_mode,
        evidence.world_lock_to_game_camera,
        evidence.world_scene_reload_count,
        evidence.minimap_source_id,
        evidence.minimap_source_path,
        evidence.minimap_source_kind,
        evidence.minimap_world_bounds,
        evidence.minimap_feature_count,
        evidence.minimap_area_count,
        evidence.minimap_marker_count,
        evidence.minimap_ed11_rift_beacon_marker_count,
        evidence.minimap_ed11_depth_fog_card_marker_count,
        evidence.minimap_ed11_selection_halo_marker_count,
        evidence.minimap_ed11_foliage_patch_marker_count,
        evidence.minimap_ed11_branch_fissure_area_count,
        evidence.minimap_ring_count,
        evidence.minimap_layer_state,
        evidence.minimap_visible_area_count,
        evidence.minimap_visible_marker_count,
        evidence.minimap_visible_ring_count,
        evidence.minimap_navigation_count,
        evidence.last_minimap_navigation,
        evidence.minimap_viewport_world_rect,
        evidence.selected_asset_label,
        evidence.selected_asset_source,
        evidence.selected_asset_id,
        evidence.selected_asset_type,
        evidence.selected_asset_title,
        evidence.selected_asset_license,
        evidence.selected_asset_license_url,
        evidence.selected_asset_source_url,
        evidence.selected_asset_relative_path,
        evidence.selected_asset_bytes_on_disk,
        evidence.selected_asset_sha256,
        evidence.selected_asset_status,
        evidence.asset_vault_record_count,
        evidence.asset_vault_usable_record_count,
        evidence.asset_vault_sources,
        evidence.asset_vault_record_types,
        evidence.asset_vault_asset_types,
        evidence.asset_vault_licenses,
        evidence.asset_vault_download_bytes_on_disk,
        evidence.asset_vault_extraction_bytes_on_disk,
        evidence.asset_vault_issue1242_p0_status,
        evidence.asset_vault_manifests,
        evidence.state_path,
        evidence.state_loaded_from_disk,
        evidence.state_save_count,
        evidence.map_build_status,
        evidence.map_build_operation_count,
        evidence.ai_coauthor_state,
        evidence.ai_coauthor_store,
        evidence.ai_coauthor_aster,
        evidence.ai_coauthor_last_error,
        evidence.dock_panel_count,
        evidence.dock_panels,
        evidence.dock_panels_physical,
        evidence.viewport_rect,
        evidence.viewport_rect_physical,
        evidence.viewport_capture_region,
        evidence.minimap_rect,
        evidence.minimap_rect_physical,
        evidence.status_rect,
        evidence.status_rect_physical,
        evidence.status_health,
        evidence.status_message,
        evidence.status_error_count,
        evidence.camera,
        evidence.play_state,
        evidence.play_camera_rig,
        evidence.play_session,
        evidence.saved_edit_snapshot,
        evidence.play_transition_count,
        evidence.play_rig_switch_count,
        evidence.selected_asset_index,
        evidence.asset_thumbnail_count,
        evidence.asset_thumbnail_warm_target_count,
        evidence.asset_thumbnail_loaded_count,
        evidence.asset_thumbnail_error_count,
        evidence.selected_asset_thumbnail,
        evidence.reference_images,
    )
}

pub fn logical_surface_size_from_physical(
    physical_width: u32,
    physical_height: u32,
    pixels_per_point: f32,
) -> Result<(f32, f32), EngineError> {
    validate_pixels_per_point(pixels_per_point)?;
    if physical_width == 0 || physical_height == 0 {
        return invalid_shell_runtime(
            "surface_size",
            "physical surface width and height must be non-zero",
        );
    }
    Ok((
        physical_width as f32 / pixels_per_point,
        physical_height as f32 / pixels_per_point,
    ))
}

pub fn validate_pixels_per_point(pixels_per_point: f32) -> Result<(), EngineError> {
    if !pixels_per_point.is_finite() || pixels_per_point <= 0.0 {
        return invalid_shell_runtime(
            "pixels_per_point",
            "egui pixels_per_point must be finite and positive",
        );
    }
    Ok(())
}

fn physical_rect_summary(rect: UiRect, pixels_per_point: f32) -> Result<String, EngineError> {
    Ok(rect_summary(scale_rect(rect, pixels_per_point)?))
}

fn scale_rect(rect: UiRect, scale: f32) -> Result<UiRect, EngineError> {
    validate_pixels_per_point(scale)?;
    UiRect::new(rect.min * scale, rect.max * scale)
}
