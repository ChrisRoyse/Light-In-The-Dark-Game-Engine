use std::ops::RangeInclusive;

use egui::{Color32, RichText, Stroke};

use super::main_editor_frame::{fixed_panel, fixed_vscroll_panel, panel_width, pos, size};
use super::*;
use crate::main_editor_assets::{draw_asset_icon, draw_minimap};

impl EditorShellRuntime {
    pub fn show(&mut self, ctx: &egui::Context) {
        self.show_top_bar(ctx);
        self.show_left_hierarchy(ctx);
        self.show_viewport_input_layer(ctx);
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

    fn show_top_bar(&mut self, ctx: &egui::Context) {
        let Some(rect) = self.panel_rect(DockPanelKind::TopModeBar) else {
            return;
        };
        fixed_panel(ctx, "editor.top_bar", rect, 0, |ui| {
            ui.horizontal_centered(|ui| {
                let available = panel_width(ui);
                let row_height = ui.available_height().clamp(20.0, 42.0);
                let mode_count = self.plan.mode_tabs.len().max(1) as f32;
                let dense = available < 980.0 || row_height < 30.0;
                let compact = dense || available < 1120.0 || row_height < 34.0;
                let title_width = if dense {
                    48.0
                } else if compact {
                    (available * 0.18).clamp(108.0, 170.0)
                } else {
                    250.0
                };
                let play_width = if dense {
                    58.0
                } else if compact {
                    96.0
                } else {
                    180.0
                };
                let trailing_pad = if dense { 18.0 } else { 0.0 };
                let reserved = title_width + play_width + trailing_pad + 10.0 + mode_count * 4.0;
                let min_mode_width = if dense { 34.0 } else { 44.0 };
                let max_mode_width = if dense { 104.0 } else { 142.0 };
                let mode_width =
                    ((available - reserved) / mode_count).clamp(min_mode_width, max_mode_width);
                let mode_font = if dense {
                    12.0
                } else if compact {
                    13.0
                } else {
                    17.0
                };
                let title_font = if dense {
                    16.0
                } else if compact {
                    20.0
                } else {
                    24.0
                };

                ui.add_sized(
                    [title_width, row_height],
                    egui::Label::new(
                        RichText::new(if dense { "LitD" } else { "Light in the Dark" })
                            .size(title_font)
                            .color(GOLD),
                    ),
                );
                ui.add_space(if dense { 4.0 } else { 8.0 });
                for mode in self.plan.mode_tabs.clone() {
                    let selected = self.plan.active_mode == mode;
                    let label = if compact {
                        mode.compact_label()
                    } else {
                        mode.label()
                    };
                    let button = egui::Button::new(
                        RichText::new(label).size(mode_font).color(if selected {
                            TEXT
                        } else {
                            TEXT_DIM
                        }),
                    )
                    .fill(if selected { GOLD_DEEP } else { PANEL_BG_SOFT })
                    .stroke(Stroke::new(
                        1.0,
                        if selected { GOLD } else { Color32::BLACK },
                    ));
                    if ui.add_sized([mode_width, row_height], button).clicked() {
                        if let Err(err) = self.switch_mode(mode) {
                            tracing::error!(error = %err, "mode switch failed");
                        }
                    }
                }
                ui.add_space((ui.available_width() - play_width - trailing_pad).max(0.0));
                let play = egui::Button::new(
                    RichText::new(if dense {
                        "Play"
                    } else if compact {
                        "Play >"
                    } else {
                        "Playtest  >"
                    })
                    .size(if dense {
                        12.0
                    } else if compact {
                        14.0
                    } else {
                        18.0
                    })
                    .color(TEXT),
                )
                .fill(Color32::from_rgb(143, 107, 48))
                .stroke(Stroke::new(1.0, GOLD));
                ui.add_sized([play_width, row_height], play);
            });
        });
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
            if compact {
                ui.add_sized(
                    [panel_width(ui), 28.0],
                    egui::TextEdit::singleline(&mut self.ai_prompt).desired_width(panel_width(ui)),
                );
            } else {
                ui.add_sized(
                    [panel_width(ui), 70.0],
                    egui::TextEdit::multiline(&mut self.ai_prompt)
                        .desired_rows(3)
                        .desired_width(panel_width(ui)),
                );
            }
            if compact {
                ui.add_sized(
                    [panel_width(ui), 12.0],
                    egui::ProgressBar::new(0.36).desired_width(panel_width(ui)),
                );
            } else {
                ui.add(egui::ProgressBar::new(0.36).desired_width(panel_width(ui)));
            }
            ui.add_sized(
                [panel_width(ui), if compact { 22.0 } else { 28.0 }],
                egui::Button::new("Generate"),
            );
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
                if response.hovered() {
                    let scroll = ui.input(|input| input.raw_scroll_delta.y);
                    if scroll != 0.0 {
                        self.plan.viewport.camera.distance =
                            (self.plan.viewport.camera.distance - scroll * 0.08).clamp(96.0, 320.0);
                    }
                }
                if response.dragged() {
                    self.plan.viewport.camera.yaw_degrees =
                        (45.0 + response.drag_delta().x * 0.04).rem_euclid(360.0);
                }
            });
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
                if let Err(err) = self.reattach_inspector() {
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
            if let Err(err) = self.reattach_inspector() {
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
                    let result = if docked {
                        self.pop_out_inspector()
                    } else {
                        self.reattach_inspector()
                    };
                    if let Err(err) = result {
                        tracing::error!(error = %err, "inspector dock toggle failed");
                    }
                }
            });
        });
        ui.separator();
        match self.plan.active_mode {
            EditorMode::Terrain => self.terrain_controls(ui),
            EditorMode::AiCoAuthor => self.ai_controls(ui),
            mode => self.generic_tool_controls(ui, mode),
        }
    }

    fn terrain_controls(&mut self, ui: &mut egui::Ui) {
        let compact = panel_width(ui) < 260.0;
        if compact {
            compact_slider(ui, "Brush Radius", &mut self.brush_radius, 4.0..=128.0);
            compact_slider(ui, "Falloff", &mut self.falloff, 0.0..=1.0);
            let combo_width = (panel_width(ui) - 82.0).max(92.0);
            ui.horizontal(|ui| {
                ui.add_sized(
                    [74.0, 18.0],
                    egui::Label::new(RichText::new("Placement").color(TEXT_DIM).size(12.0)),
                );
                egui::ComboBox::from_id_salt("terrain_placement_compact")
                    .width(combo_width)
                    .selected_text(self.placement.label())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.placement,
                            PlacementMode::RandomRotation,
                            "Random Rotation",
                        );
                        ui.selectable_value(
                            &mut self.placement,
                            PlacementMode::AlignToNormal,
                            "Align",
                        );
                        ui.selectable_value(
                            &mut self.placement,
                            PlacementMode::GridSnap,
                            "Grid Snap",
                        );
                    });
            });
            compact_slider(ui, "Scale Min", &mut self.scale_min, 0.2..=2.0);
            compact_slider(ui, "Scale Max", &mut self.scale_max, 0.2..=2.5);
            compact_slider(ui, "Density", &mut self.density, 0.0..=100.0);
        } else {
            ui.add(egui::Slider::new(&mut self.brush_radius, 4.0..=128.0).text("Brush Radius"));
            ui.add(egui::Slider::new(&mut self.falloff, 0.0..=1.0).text("Falloff"));
            egui::ComboBox::from_label("Placement")
                .selected_text(self.placement.label())
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.placement,
                        PlacementMode::RandomRotation,
                        "Random Rotation",
                    );
                    ui.selectable_value(&mut self.placement, PlacementMode::AlignToNormal, "Align");
                    ui.selectable_value(&mut self.placement, PlacementMode::GridSnap, "Grid Snap");
                });
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::Slider::new(&mut self.scale_min, 0.2..=2.0).text("Scale Min"));
                ui.add(egui::Slider::new(&mut self.scale_max, 0.2..=2.5).text("Max"));
            });
            ui.add(egui::Slider::new(&mut self.density, 0.0..=100.0).text("Density"));
        }
        ui.separator();
        let columns = ((panel_width(ui) + 8.0) / 58.0).floor().clamp(2.0, 4.0) as usize;
        let icon_size = if compact { 44.0 } else { 50.0 };
        let palette_limit = if compact { 4 } else { 8 };
        egui::Grid::new("doodad_palette")
            .num_columns(columns)
            .spacing([8.0, 8.0])
            .show(ui, |ui| {
                for (index, asset) in self.asset_entries.iter().enumerate().take(palette_limit) {
                    let (rect, response) = ui.allocate_exact_size(
                        egui::vec2(icon_size, icon_size),
                        egui::Sense::click(),
                    );
                    draw_asset_icon(ui.painter(), rect, asset.icon, self.selected_asset == index);
                    let response = response
                        .on_hover_text(format!("{}\n{}", asset.source, asset.relative_path));
                    if response.clicked() {
                        self.selected_asset = index;
                    }
                    if (index + 1) % columns == 0 {
                        ui.end_row();
                    }
                }
            });
    }

    fn ai_controls(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Grounded prompt").color(TEXT_DIM));
        ui.add(
            egui::TextEdit::multiline(&mut self.ai_prompt)
                .desired_rows(5)
                .desired_width(panel_width(ui)),
        );
        ui.add(egui::ProgressBar::new(0.68).text("Calyx grounding"));
        ui.add_sized(
            [panel_width(ui), 30.0],
            egui::Button::new("Generate Proposal"),
        );
        ui.add_sized([panel_width(ui), 30.0], egui::Button::new("Apply To World"));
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

    fn show_minimap(&mut self, ctx: &egui::Context) {
        let Some(rect) = self.panel_rect(DockPanelKind::Minimap) else {
            return;
        };
        fixed_panel(ctx, "editor.minimap", rect, 3, |ui| {
            ui.label(RichText::new("World Map").color(TEXT).strong());
            let (map_rect, _) = ui.allocate_exact_size(
                egui::vec2(panel_width(ui), (ui.available_height() - 4.0).max(64.0)),
                egui::Sense::hover(),
            );
            draw_minimap(ui, map_rect);
        });
    }

    fn show_content_browser(&mut self, ctx: &egui::Context) {
        let Some(rect) = self.panel_rect(DockPanelKind::ContentBrowser) else {
            return;
        };
        fixed_panel(ctx, "editor.content_browser", rect, 3, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Content Browser").strong().color(TEXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} assets", self.asset_entries.len())).color(GOLD),
                    );
                });
            });
            let available_height = ui.available_height().max(0.0);
            let tile = content_browser_tile_metrics(available_height);
            egui::ScrollArea::horizontal()
                .auto_shrink([false, false])
                .max_height(available_height)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (index, asset) in self.asset_entries.iter().enumerate() {
                            ui.vertical(|ui| {
                                ui.set_width(tile.item_width);
                                let (rect, response) = ui.allocate_exact_size(
                                    egui::vec2(tile.icon_size, tile.icon_size),
                                    egui::Sense::click(),
                                );
                                draw_asset_icon(
                                    ui.painter(),
                                    rect,
                                    asset.icon,
                                    self.selected_asset == index,
                                );
                                let response = response.on_hover_text(format!(
                                    "{}\n{}",
                                    asset.source, asset.relative_path
                                ));
                                if response.clicked() {
                                    self.selected_asset = index;
                                }
                                if tile.label_height > 0.0 {
                                    ui.add_sized(
                                        [tile.item_width, tile.label_height],
                                        egui::Label::new(
                                            RichText::new(compact_asset_label(&asset.label))
                                                .size(tile.label_font)
                                                .color(TEXT),
                                        )
                                        .truncate(),
                                    );
                                }
                            });
                            ui.add_space(tile.item_spacing);
                        }
                    });
                });
        });
    }

    fn show_status(&mut self, ctx: &egui::Context) {
        let Some(rect) = self.panel_rect(DockPanelKind::StatusStrip) else {
            return;
        };
        fixed_panel(ctx, "editor.status", rect, 0, |ui| {
            let compact = ui.available_width() < 760.0 || ui.available_height() < 24.0;
            let font = if compact { 12.0 } else { 14.0 };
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
                ui.label(RichText::new("No Errors").size(font).color(GOOD));
                ui.separator();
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
        ui.add_sized(
            [74.0, 18.0],
            egui::Label::new(RichText::new(label).color(TEXT_DIM).size(12.0)),
        );
        ui.add(egui::Slider::new(value, range).show_value(true));
    });
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ContentBrowserTileMetrics {
    pub icon_size: f32,
    pub item_width: f32,
    pub item_spacing: f32,
    pub label_font: f32,
    pub label_height: f32,
}

pub(super) fn content_browser_tile_metrics(available_height: f32) -> ContentBrowserTileMetrics {
    let available_height = available_height.max(0.0);
    let label_height = if available_height < 72.0 {
        0.0
    } else if available_height < 126.0 {
        16.0
    } else {
        32.0
    };
    let gap = if label_height > 0.0 { 4.0 } else { 0.0 };
    let icon_room = (available_height - label_height - gap).max(0.0);
    let icon_size = if icon_room < 42.0 {
        icon_room
    } else {
        icon_room.min(78.0)
    };
    let compact = available_height < 126.0;
    ContentBrowserTileMetrics {
        icon_size,
        item_width: if compact { icon_size.max(58.0) } else { 86.0 },
        item_spacing: if compact { 10.0 } else { 18.0 },
        label_font: if compact { 11.0 } else { 12.0 },
        label_height,
    }
}
