use std::ops::RangeInclusive;

use egui::RichText;
use litd_editor::editor_commands::{COMMAND_INSPECTOR_POP_OUT, COMMAND_INSPECTOR_REATTACH};

use super::main_editor_asset_entries::compact_asset_label;
use super::main_editor_frame::{fixed_panel, fixed_vscroll_panel, panel_width, pos, size};
use super::*;
use crate::main_editor_assets::draw_asset_icon;

impl EditorShellRuntime {
    pub fn show(&mut self, ctx: &egui::Context) {
        self.handle_editor_command_shortcuts(ctx);
        self.show_top_bar(ctx);
        self.show_command_palette(ctx);
        self.show_left_hierarchy(ctx);
        self.show_viewport_input_layer(ctx);
        self.show_letterbox_overlay(ctx);
        if self.inspector_docked() {
            self.show_right_inspector(ctx);
        } else {
            self.show_popped_placeholder(ctx);
            self.show_floating_inspector(ctx);
        }
        self.show_minimap(ctx);
        self.show_content_browser(ctx);
        self.show_status(ctx);
    }

    fn show_left_hierarchy(&mut self, ctx: &egui::Context) {
        let Some(rect) = self.panel_rect(DockPanelKind::LeftHierarchy) else {
            return;
        };
        fixed_vscroll_panel(ctx, "editor.left_hierarchy", rect, 4, |ui| {
            let compact = panel_width(ui) < 240.0 || rect.size().y < 520.0;
            ui.label(RichText::new("World").strong().color(TEXT));
            ui.separator();
            egui::CollapsingHeader::new("Environment")
                .default_open(true)
                .show(ui, |ui| {
                    ui.label("Terrain");
                    ui.label("Water");
                    ui.label("Paths");
                    ui.label("Doodads");
                    ui.label("Buildings");
                });
            for label in ["Units", "Regions", "Cameras", "Sounds"] {
                egui::CollapsingHeader::new(label)
                    .default_open(false)
                    .show(ui, |ui| {
                        ui.label(RichText::new("No selection").color(TEXT_DIM));
                    });
            }
            let ai_block_height = if compact { 150.0 } else { 154.0 };
            ui.add_space((ui.available_height() - ai_block_height).max(8.0));
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(RichText::new("AI Co-Author").strong().color(TEXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new("x").color(GOLD));
                });
            });
            self.ai_coauthor_compact_prompt(ui, compact);
        });
    }

    fn show_viewport_input_layer(&mut self, ctx: &egui::Context) {
        let rect = self.plan.viewport.rect_px;
        egui::Area::new(egui::Id::new("editor.world_view"))
            .fixed_pos(pos(rect.min))
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                let (_view_rect, response) =
                    ui.allocate_exact_size(size(rect), egui::Sense::click_and_drag());
                if self.world_layers.lock_to_game_camera {
                    return;
                }
                if let Some(payload) = response
                    .dnd_hover_payload::<main_editor_content_browser::ContentBrowserDragPayload>(
                ) {
                    if let Some(pos) = ui.input(|input| input.pointer.hover_pos()) {
                        self.preview_content_browser_drop(&payload.asset_indices, pos);
                    }
                }
                if let Some(payload) = response
                    .dnd_release_payload::<main_editor_content_browser::ContentBrowserDragPayload>(
                ) {
                    if let Some(pos) = ui.input(|input| input.pointer.latest_pos()) {
                        if let Err(err) =
                            self.drop_content_browser_assets(&payload.asset_indices, pos)
                        {
                            self.last_asset_drop_error = err.to_string();
                            tracing::error!(error = %err, "content-browser asset drop failed");
                        }
                    }
                    return;
                }
                let mut control = WorldViewCameraControlInput::ZERO;
                if response.hovered() {
                    let scroll = ui.input(|input| input.raw_scroll_delta.y);
                    if scroll != 0.0 {
                        control.zoom_delta_px = scroll;
                    }
                }
                if response.dragged() {
                    let (delta, pan_mode) = ui.input(|input| {
                        (
                            input.pointer.delta(),
                            input.pointer.button_down(egui::PointerButton::Middle)
                                || input.modifiers.shift,
                        )
                    });
                    let delta = EngineVec2::new(delta.x, delta.y);
                    if pan_mode {
                        control.pan_delta_px = delta;
                    } else {
                        control.orbit_delta_px = delta;
                    }
                }
                if control.has_motion()
                    && let Err(err) = self.apply_world_view_camera_control(control)
                {
                    tracing::error!(error = %err, "world-view camera control failed");
                }
            });
    }

    fn show_letterbox_overlay(&self, ctx: &egui::Context) {
        if !self.world_layers.letterbox_mode {
            return;
        }
        let rect = self.plan.viewport.rect_px;
        let bar_height = (rect.size().y * 0.105).clamp(18.0, 72.0);
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("editor.letterbox_overlay"),
        ));
        let top = UiRect::new(
            rect.min,
            EngineVec2::new(rect.max.x, rect.min.y + bar_height),
        );
        let bottom = UiRect::new(
            EngineVec2::new(rect.min.x, rect.max.y - bar_height),
            rect.max,
        );
        if let (Ok(top), Ok(bottom)) = (top, bottom) {
            painter.rect_filled(
                egui::Rect::from_min_max(pos(top.min), pos(top.max)),
                0.0,
                Color32::BLACK,
            );
            painter.rect_filled(
                egui::Rect::from_min_max(pos(bottom.min), pos(bottom.max)),
                0.0,
                Color32::BLACK,
            );
        }
    }

    fn show_right_inspector(&mut self, ctx: &egui::Context) {
        let Some(rect) = self.panel_rect(DockPanelKind::RightInspector) else {
            return;
        };
        fixed_vscroll_panel(ctx, "editor.right_inspector", rect, 4, |ui| {
            self.inspector_contents(ui, true);
        });
    }

    fn show_popped_placeholder(&mut self, ctx: &egui::Context) {
        let Some(rect) = self.panel_rect(DockPanelKind::RightInspector) else {
            return;
        };
        fixed_panel(ctx, "editor.right_placeholder", rect, 4, |ui| {
            ui.label(RichText::new("Tool Inspector").strong().color(TEXT));
            ui.label(RichText::new("Popped out").color(TEXT_DIM));
            if ui.button("Dock").clicked() {
                if let Err(err) =
                    self.invoke_editor_command_by_id(COMMAND_INSPECTOR_REATTACH, "panel")
                {
                    tracing::error!(error = %err, "inspector reattach failed");
                }
            }
        });
    }

    fn show_floating_inspector(&mut self, ctx: &egui::Context) {
        let Some(panel) = self
            .plan
            .panel(DockPanelKind::RightInspector)
            .and_then(|panel| panel.floating_rect_px)
        else {
            return;
        };
        let mut open = true;
        egui::Window::new(self.plan.active_inspector.title.clone())
            .id(egui::Id::new("editor.inspector.floating"))
            .default_pos(pos(panel.min))
            .default_size(size(panel))
            .scroll([true, true])
            .open(&mut open)
            .show(ctx, |ui| {
                self.inspector_contents(ui, false);
            });
        if !open {
            if let Err(err) = self.invoke_editor_command_by_id(COMMAND_INSPECTOR_REATTACH, "panel")
            {
                tracing::error!(error = %err, "inspector close reattach failed");
            }
        }
    }

    fn inspector_contents(&mut self, ui: &mut egui::Ui, docked: bool) {
        let compact = panel_width(ui) < 260.0;
        let dense = panel_width(ui) < 235.0;
        let title = if compact {
            if dense {
                self.plan.active_mode.compact_label().to_string()
            } else {
                format!("{} Brush", self.plan.active_mode.label())
            }
        } else {
            format!(
                "{}  /  {}",
                self.plan.active_mode.label(),
                self.plan.active_inspector.title
            )
        };
        let dock_label = match (compact, docked) {
            (true, true) => "Pop",
            (_, true) => "Pop Out",
            _ => "Dock",
        };
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(title)
                    .size(if compact { 13.0 } else { 14.0 })
                    .strong()
                    .color(TEXT),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(dock_label).clicked() {
                    let command_id = if docked {
                        COMMAND_INSPECTOR_POP_OUT
                    } else {
                        COMMAND_INSPECTOR_REATTACH
                    };
                    if let Err(err) = self.invoke_editor_command_by_id(command_id, "panel") {
                        tracing::error!(error = %err, "inspector dock toggle failed");
                    }
                }
            });
        });
        ui.separator();
        self.intelligence_surfaces_panel(ui);
        ui.separator();
        match self.plan.active_mode {
            EditorMode::Terrain => self.terrain_controls(ui),
            EditorMode::Objects => self.object_controls(ui),
            EditorMode::Triggers => self.trigger_controls(ui),
            EditorMode::AiCoAuthor => self.ai_controls(ui),
            EditorMode::Vfx => self.vfx_controls(ui),
            mode => self.generic_tool_controls(ui, mode),
        }
    }

    fn terrain_controls(&mut self, ui: &mut egui::Ui) {
        let compact = panel_width(ui) < 260.0;
        let short = ui.available_height() < 470.0;
        self.world_creation_controls(ui);
        ui.separator();
        compact_slider(ui, "Brush Radius", &mut self.brush_radius, 4.0..=128.0);
        compact_slider(ui, "Falloff", &mut self.falloff, 0.0..=1.0);
        placement_control(ui, &mut self.placement);
        compact_slider(ui, "Scale Min", &mut self.scale_min, 0.2..=2.0);
        compact_slider(ui, "Scale Max", &mut self.scale_max, 0.2..=2.5);
        compact_slider(ui, "Density", &mut self.density, 0.0..=100.0);
        foliage_brush_buttons(ui, self);
        self.camera_navigation_controls(ui);
        self.selected_asset_provenance(ui);
        ui.separator();
        let columns = ((panel_width(ui) + 8.0) / 58.0).floor().clamp(2.0, 4.0) as usize;
        let icon_size = if short {
            38.0
        } else if compact {
            44.0
        } else {
            50.0
        };
        let palette_limit = if short {
            columns
        } else if compact {
            4
        } else {
            8
        };
        egui::Grid::new("doodad_palette")
            .num_columns(columns)
            .spacing([if short { 6.0 } else { 8.0 }, if short { 6.0 } else { 8.0 }])
            .show(ui, |ui| {
                for index in 0..self.asset_entries.len().min(palette_limit) {
                    let asset = self.asset_entries[index].clone();
                    let (rect, response) = ui.allocate_exact_size(
                        egui::vec2(icon_size, icon_size),
                        egui::Sense::click(),
                    );
                    draw_asset_icon(ui.painter(), rect, asset.icon, self.selected_asset == index);
                    let response = response
                        .on_hover_text(format!("{}\n{}", asset.source, asset.relative_path));
                    if response.clicked() {
                        self.select_asset(index);
                    }
                    if (index + 1) % columns == 0 {
                        ui.end_row();
                    }
                }
            });
    }

    fn selected_asset_provenance(&mut self, ui: &mut egui::Ui) {
        let Some(asset) = self.selected_asset_entry() else {
            ui.separator();
            ui.label(
                RichText::new("Selected: asset vault not loaded for Objects mode startup")
                    .size(12.0)
                    .strong()
                    .color(GOLD),
            );
            return;
        };
        let short_sha = asset.sha256.chars().take(12).collect::<String>();
        ui.separator();
        ui.label(
            RichText::new(format!("Selected: {}", compact_asset_label(&asset.label)))
                .size(12.0)
                .strong()
                .color(GOLD),
        );
        ui.label(
            RichText::new(format!(
                "{} / {} / {}",
                asset.source, asset.asset_type, asset.license
            ))
            .size(11.0)
            .color(TEXT_DIM),
        );
        ui.label(
            RichText::new(format!("{} / sha {}", asset.status, short_sha))
                .size(11.0)
                .color(TEXT_DIM),
        );
        self.model_previewer_panel(ui);
    }

    fn generic_tool_controls(&mut self, ui: &mut egui::Ui, mode: EditorMode) {
        ui.label(RichText::new(self.plan.active_inspector.tool_id.clone()).color(TEXT_DIM));
        for control in self.plan.active_inspector.primary_controls.clone() {
            ui.add_sized(
                [panel_width(ui), 28.0],
                egui::Button::new(format!("{}: {}", mode.label(), control)),
            );
        }
    }

    fn object_controls(&mut self, ui: &mut egui::Ui) {
        let compact = panel_width(ui) < 260.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Object Browser").strong().color(TEXT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Duplicate").clicked() {
                    self.duplicate_object_editor_selection();
                }
            });
        });
        egui::ScrollArea::vertical()
            .id_salt("object_editor_browser")
            .max_height(if compact { 88.0 } else { 116.0 })
            .show(ui, |ui| {
                let objects = self
                    .object_editor_document
                    .objects
                    .values()
                    .map(|object| {
                        (
                            object.id.clone(),
                            object
                                .properties
                                .get("object.display_name")
                                .cloned()
                                .unwrap_or_else(|| object.id.clone()),
                            object.kind.clone(),
                        )
                    })
                    .collect::<Vec<_>>();
                for (id, label, kind) in objects {
                    let selected = self.object_editor_selected_object == id;
                    let text = if compact {
                        format!("{label}  {kind}")
                    } else {
                        format!("{label}  /  {kind}")
                    };
                    if ui.selectable_label(selected, text).clicked() {
                        self.object_editor_selected_object = id;
                    }
                }
            });
        ui.separator();
        self.object_manager_panel(ui);
        ui.separator();
        let Some(object) = self
            .object_editor_document
            .objects
            .get(&self.object_editor_selected_object)
            .cloned()
        else {
            ui.label(RichText::new("Missing selection").color(ERROR));
            return;
        };
        ui.label(
            RichText::new(
                object
                    .properties
                    .get("object.display_name")
                    .cloned()
                    .unwrap_or_else(|| object.id.clone()),
            )
            .size(13.0)
            .strong()
            .color(GOLD),
        );
        let validation = litd_editor::object_editor::validate_unit_object_for_lowering(&object);
        let status = if validation.valid {
            ("LowerUnit valid", GOOD)
        } else {
            ("LowerUnit blocked", ERROR)
        };
        ui.label(RichText::new(status.0).color(status.1).size(12.0));
        egui::Grid::new("object_editor_fields")
            .num_columns(3)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                for field in validation.fields {
                    ui.label(RichText::new(field.field).size(11.0).color(TEXT_DIM));
                    ui.label(RichText::new(field.value).size(11.0).color(TEXT));
                    ui.label(
                        RichText::new(if field.valid { "ok" } else { "bad" })
                            .size(11.0)
                            .color(if field.valid { GOOD } else { ERROR }),
                    );
                    ui.end_row();
                }
            });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Move 310").clicked() {
                self.set_object_editor_property("stats.move_speed", "310");
            }
            if ui.button("Add Leap").clicked() {
                self.set_object_editor_property(
                    "abilities.normal",
                    "ability.issue732.defend,ability.issue732.guardian_leap",
                );
            }
            if ui.button("Revert").clicked() {
                self.revert_object_editor_selection();
            }
        });
        ui.label(
            RichText::new(format!("Action: {}", self.object_editor_last_action))
                .size(11.0)
                .color(TEXT_DIM),
        );
    }

    fn duplicate_object_editor_selection(&mut self) {
        let Some(source) = self
            .object_editor_document
            .objects
            .get(&self.object_editor_selected_object)
            .cloned()
        else {
            self.object_editor_last_action = "missing selection".to_string();
            return;
        };
        if source.kind != "Unit" {
            self.object_editor_last_action = "select a Unit".to_string();
            return;
        }
        let new_id = "unit.issue732.guardian_footman";
        if self.object_editor_document.objects.contains_key(new_id) {
            self.object_editor_selected_object = new_id.to_string();
            self.object_editor_last_action = "collision handled".to_string();
            return;
        }
        let mut duplicate = source.clone();
        duplicate.id = new_id.to_string();
        duplicate.parent = None;
        duplicate
            .properties
            .insert("object.base_id".to_string(), source.id.clone());
        duplicate
            .properties
            .insert("object.rawcode".to_string(), "u732".to_string());
        duplicate.properties.insert(
            "object.display_name".to_string(),
            "Guardian Footman".to_string(),
        );
        duplicate
            .properties
            .insert("object.category".to_string(), "Unit".to_string());
        duplicate
            .properties
            .insert("stats.move_speed".to_string(), "310".to_string());
        duplicate.properties.insert(
            "abilities.normal".to_string(),
            "ability.issue732.defend,ability.issue732.guardian_leap".to_string(),
        );
        match self.object_editor_document.upsert_object(duplicate) {
            Ok(()) => {
                self.object_editor_selected_object = new_id.to_string();
                self.object_editor_last_action = "duplicated".to_string();
            }
            Err(error) => {
                self.object_editor_last_action = error.to_string();
            }
        }
    }

    fn set_object_editor_property(&mut self, key: &str, value: &str) {
        let Some(object) = self
            .object_editor_document
            .objects
            .get_mut(&self.object_editor_selected_object)
        else {
            self.object_editor_last_action = "missing selection".to_string();
            return;
        };
        object.properties.insert(key.to_string(), value.to_string());
        self.object_editor_last_action = format!("{key} updated");
    }

    fn revert_object_editor_selection(&mut self) {
        if self.object_editor_selected_object == "unit.issue732.guardian_footman" {
            self.object_editor_document
                .objects
                .remove("unit.issue732.guardian_footman");
            self.object_editor_selected_object = "base.unit.footman".to_string();
            self.object_editor_last_action = "reverted".to_string();
        } else {
            self.object_editor_last_action = "base unchanged".to_string();
        }
    }

    fn show_status(&mut self, ctx: &egui::Context) {
        let Some(rect) = self.panel_rect(DockPanelKind::StatusStrip) else {
            return;
        };
        fixed_panel(ctx, "editor.status", rect, 0, |ui| {
            let compact = ui.available_width() < 760.0 || ui.available_height() < 24.0;
            let font = if compact { 12.0 } else { 14.0 };
            let status = self.status_summary();
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(if compact {
                        "Saved: auto"
                    } else {
                        "Saved State: Auto-saved 2 mins ago"
                    })
                    .size(font)
                    .color(TEXT),
                );
                ui.separator();
                let status_color = if status.error_count == 0 { GOOD } else { ERROR };
                ui.label(
                    RichText::new(status.label(compact))
                        .size(font)
                        .color(status_color),
                );
                ui.separator();
                if self.play_running() {
                    ui.label(RichText::new("Play Mode Active").size(font).color(GOLD));
                    ui.separator();
                }
                ui.label(
                    RichText::new(if compact {
                        "AI: 1250/5000"
                    } else {
                        "AI Tokens: 1250/5000"
                    })
                    .size(font)
                    .color(TEXT_DIM),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new("FPS: 60").size(font).color(TEXT));
                });
            });
        });
    }
}

fn compact_slider(ui: &mut egui::Ui, label: &str, value: &mut f32, range: RangeInclusive<f32>) {
    ui.horizontal(|ui| {
        let available = panel_width(ui);
        let value_text = compact_slider_value(label, *value);
        if available < 230.0 {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [(available - 52.0).max(96.0), 18.0],
                        egui::Label::new(RichText::new(label).color(TEXT_DIM).size(12.0)),
                    );
                    ui.add_sized(
                        [44.0, 18.0],
                        egui::Label::new(RichText::new(value_text).color(TEXT).size(12.0)),
                    );
                });
                ui.add_sized(
                    [available, 18.0],
                    egui::Slider::new(value, range).show_value(false),
                );
            });
            return;
        }
        let label_width = 74.0_f32.min(available * 0.42);
        let value_width = if available < 210.0 { 34.0 } else { 44.0 };
        let slider_width = (available - label_width - value_width - 14.0).max(42.0);
        ui.add_sized(
            [label_width, 18.0],
            egui::Label::new(RichText::new(label).color(TEXT_DIM).size(12.0)),
        );
        ui.add_sized(
            [slider_width, 18.0],
            egui::Slider::new(value, range).show_value(false),
        );
        ui.add_sized(
            [value_width, 18.0],
            egui::Label::new(RichText::new(value_text).color(TEXT).size(12.0)),
        );
    });
}

fn placement_control(ui: &mut egui::Ui, placement: &mut PlacementMode) {
    let available = panel_width(ui);
    let add_combo = |ui: &mut egui::Ui, width: f32, placement: &mut PlacementMode| {
        egui::ComboBox::from_id_salt("terrain_placement")
            .width(width)
            .selected_text(placement.label())
            .show_ui(ui, |ui| {
                ui.selectable_value(placement, PlacementMode::RandomRotation, "Random Rotation");
                ui.selectable_value(placement, PlacementMode::AlignToNormal, "Align");
                ui.selectable_value(placement, PlacementMode::GridSnap, "Grid Snap");
            });
    };
    if available < 230.0 {
        ui.vertical(|ui| {
            ui.label(RichText::new("Placement").color(TEXT_DIM).size(12.0));
            add_combo(ui, available, placement);
        });
    } else {
        ui.horizontal(|ui| {
            ui.add_sized(
                [74.0, 18.0],
                egui::Label::new(RichText::new("Placement").color(TEXT_DIM).size(12.0)),
            );
            add_combo(ui, (available - 82.0).max(92.0), placement);
        });
    }
}

fn foliage_brush_buttons(ui: &mut egui::Ui, runtime: &mut EditorShellRuntime) {
    let available = panel_width(ui);
    let button_width = ((available - 8.0) * 0.5).max(68.0);
    ui.horizontal(|ui| {
        if ui
            .add_sized([button_width, 24.0], egui::Button::new("Add Foliage"))
            .clicked()
        {
            if let Err(err) = runtime.add_foliage_density_brush() {
                tracing::error!(error = %err, "foliage density brush add failed");
                runtime.record_command_error(
                    "editor.foliage.add_brush",
                    "panel",
                    format_args!("{err}"),
                );
            }
        }
        if ui
            .add_sized([button_width, 24.0], egui::Button::new("Erase"))
            .clicked()
        {
            if let Err(err) = runtime.erase_foliage_density_brush() {
                tracing::error!(error = %err, "foliage density brush erase failed");
                runtime.record_command_error(
                    "editor.foliage.erase_brush",
                    "panel",
                    format_args!("{err}"),
                );
            }
        }
    });
}

fn compact_slider_value(label: &str, value: f32) -> String {
    if label == "Falloff" || label.starts_with("Scale") {
        format!("{value:.2}")
    } else {
        format!("{value:.0}")
    }
}
