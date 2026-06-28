use egui::{Color32, RichText, Stroke};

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
                let mode_count = self.plan.mode_tabs.len().max(1) as f32;
                let compact = available < 1120.0;
                let title_width = if compact {
                    (available * 0.18).clamp(108.0, 170.0)
                } else {
                    250.0
                };
                let play_width = if compact { 96.0 } else { 180.0 };
                let reserved = title_width + play_width + 10.0 + mode_count * 4.0;
                let mode_width = ((available - reserved) / mode_count).clamp(44.0, 142.0);
                let mode_font = if compact { 13.0 } else { 17.0 };

                ui.add_sized(
                    [title_width, 42.0],
                    egui::Label::new(
                        RichText::new("Light in the Dark")
                            .size(if compact { 20.0 } else { 24.0 })
                            .color(GOLD),
                    ),
                );
                ui.add_space(8.0);
                for mode in self.plan.mode_tabs.clone() {
                    let selected = self.plan.active_mode == mode;
                    let label = if compact {
                        mode.compact_label()
                    } else {
                        mode.label()
                    };
                    let button = egui::Button::new(RichText::new(label).size(mode_font))
                        .fill(if selected { GOLD_DEEP } else { PANEL_BG_SOFT })
                        .stroke(Stroke::new(
                            1.0,
                            if selected { GOLD } else { Color32::BLACK },
                        ));
                    if ui.add_sized([mode_width, 42.0], button).clicked() {
                        if let Err(err) = self.switch_mode(mode) {
                            tracing::error!(error = %err, "mode switch failed");
                        }
                    }
                }
                ui.add_space((ui.available_width() - play_width).max(4.0));
                let play = egui::Button::new(
                    RichText::new(if compact { "Play >" } else { "Playtest  >" })
                        .size(if compact { 14.0 } else { 18.0 }),
                )
                .fill(Color32::from_rgb(143, 107, 48))
                .stroke(Stroke::new(1.0, GOLD));
                ui.add_sized([play_width, 42.0], play);
            });
        });
    }

    fn show_left_hierarchy(&mut self, ctx: &egui::Context) {
        let Some(rect) = self.panel_rect(DockPanelKind::LeftHierarchy) else {
            return;
        };
        fixed_panel(ctx, "editor.left_hierarchy", rect, 4, |ui| {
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
            ui.add_space(190.0_f32.max(rect.size().y * 0.2));
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(RichText::new("AI Co-Author").strong().color(TEXT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new("x").color(GOLD));
                });
            });
            ui.add(
                egui::TextEdit::multiline(&mut self.ai_prompt)
                    .desired_rows(3)
                    .desired_width(panel_width(ui)),
            );
            ui.add(egui::ProgressBar::new(0.36).desired_width(panel_width(ui)));
            ui.add_sized([panel_width(ui), 28.0], egui::Button::new("Generate"));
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
        fixed_panel(ctx, "editor.right_inspector", rect, 4, |ui| {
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
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{}  /  {}",
                    self.plan.active_mode.label(),
                    self.plan.active_inspector.title
                ))
                .strong()
                .color(TEXT),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if docked { "Pop Out" } else { "Dock" };
                if ui.button(label).clicked() {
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
        ui.horizontal(|ui| {
            ui.add(egui::Slider::new(&mut self.scale_min, 0.2..=2.0).text("Scale Min"));
            ui.add(egui::Slider::new(&mut self.scale_max, 0.2..=2.5).text("Max"));
        });
        ui.add(egui::Slider::new(&mut self.density, 0.0..=100.0).text("Density"));
        ui.separator();
        egui::Grid::new("doodad_palette")
            .num_columns(4)
            .spacing([8.0, 8.0])
            .show(ui, |ui| {
                for (index, asset) in self.asset_entries.iter().enumerate().take(8) {
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(50.0, 50.0), egui::Sense::click());
                    draw_asset_icon(ui.painter(), rect, asset.icon, self.selected_asset == index);
                    let response = response
                        .on_hover_text(format!("{}\n{}", asset.source, asset.relative_path));
                    if response.clicked() {
                        self.selected_asset = index;
                    }
                    if (index + 1) % 4 == 0 {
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
            egui::ScrollArea::horizontal().show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (index, asset) in self.asset_entries.iter().enumerate() {
                        ui.vertical(|ui| {
                            let (rect, response) = ui
                                .allocate_exact_size(egui::vec2(78.0, 72.0), egui::Sense::click());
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
                            ui.label(
                                RichText::new(compact_asset_label(&asset.label))
                                    .size(12.0)
                                    .color(TEXT),
                            );
                        });
                        ui.add_space(18.0);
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
            ui.horizontal_centered(|ui| {
                ui.label(RichText::new("Saved State: Auto-saved 2 mins ago").color(TEXT));
                ui.separator();
                ui.label(RichText::new("No Errors").color(GOOD));
                ui.separator();
                ui.label(RichText::new("AI Tokens: 1250/5000").color(TEXT_DIM));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new("FPS: 60").color(TEXT));
                });
            });
        });
    }
}

fn fixed_panel(
    ctx: &egui::Context,
    id: &'static str,
    rect: UiRect,
    radius: u8,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    egui::Area::new(egui::Id::new(id))
        .fixed_pos(pos(rect.min))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let panel_size = size(rect);
            ui.set_min_size(panel_size);
            ui.set_max_size(panel_size);
            egui::Frame::default()
                .fill(PANEL_BG)
                .stroke(Stroke::new(1.0, GOLD_DEEP))
                .corner_radius(egui::CornerRadius::same(radius))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    let inner_size = (panel_size - egui::vec2(16.0, 16.0)).max(egui::Vec2::ZERO);
                    ui.set_min_size(inner_size);
                    ui.set_max_size(inner_size);
                    add_contents(ui);
                });
        });
}

fn pos(point: EngineVec2) -> egui::Pos2 {
    egui::pos2(point.x, point.y)
}

fn size(rect: UiRect) -> egui::Vec2 {
    egui::vec2(rect.size().x, rect.size().y)
}

fn panel_width(ui: &egui::Ui) -> f32 {
    ui.available_width().clamp(64.0, 4096.0)
}
