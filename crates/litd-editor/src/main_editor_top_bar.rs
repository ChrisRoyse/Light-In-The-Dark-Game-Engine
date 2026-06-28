use egui::{Color32, RichText, Stroke};

use super::main_editor_frame::{fixed_panel, panel_width};
use super::main_editor_play::{PLAY_CAMERA_RIGS, play_camera_rig_label};
use super::*;

impl EditorShellRuntime {
    pub(crate) fn show_top_bar(&mut self, ctx: &egui::Context) {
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
                let title_width = title_width(available, dense, compact);
                let play_width = play_width(dense, compact);
                let rig_width = if dense {
                    0.0
                } else if compact {
                    108.0
                } else {
                    146.0
                };
                let trailing_pad = if dense { 18.0 } else { 0.0 };
                let reserved =
                    title_width + play_width + rig_width + trailing_pad + 16.0 + mode_count * 4.0;
                let mode_width = ((available - reserved) / mode_count).clamp(
                    if dense { 34.0 } else { 44.0 },
                    if dense { 104.0 } else { 142.0 },
                );
                let mode_font = if dense {
                    12.0
                } else if compact {
                    13.0
                } else {
                    17.0
                };

                ui.add_sized(
                    [title_width, row_height],
                    egui::Label::new(
                        RichText::new(if dense { "LitD" } else { "Light in the Dark" })
                            .size(if dense {
                                16.0
                            } else if compact {
                                20.0
                            } else {
                                24.0
                            })
                            .color(GOLD),
                    ),
                );
                ui.add_space(if dense { 4.0 } else { 8.0 });
                for mode in self.plan.mode_tabs.clone() {
                    self.show_mode_button(ui, mode, mode_width, row_height, mode_font, compact);
                }
                ui.add_space(
                    (ui.available_width() - play_width - rig_width - trailing_pad - 8.0).max(0.0),
                );
                if !dense {
                    self.show_play_camera_rig_combo(ui, rig_width);
                    ui.add_space(6.0);
                }
                self.show_play_toggle(ui, play_width, row_height, dense, compact);
            });
        });
    }

    fn show_mode_button(
        &mut self,
        ui: &mut egui::Ui,
        mode: EditorMode,
        width: f32,
        height: f32,
        font: f32,
        compact: bool,
    ) {
        let selected = self.plan.active_mode == mode;
        let label = if compact {
            mode.compact_label()
        } else {
            mode.label()
        };
        let button = egui::Button::new(RichText::new(label).size(font).color(if selected {
            TEXT
        } else {
            TEXT_DIM
        }))
        .fill(if selected { GOLD_DEEP } else { PANEL_BG_SOFT })
        .stroke(Stroke::new(
            1.0,
            if selected { GOLD } else { Color32::BLACK },
        ));
        if ui.add_sized([width, height], button).clicked() {
            if let Err(err) = self.switch_mode(mode) {
                tracing::error!(error = %err, "mode switch failed");
            }
        }
    }

    fn show_play_camera_rig_combo(&mut self, ui: &mut egui::Ui, width: f32) {
        egui::ComboBox::from_id_salt("play_camera_rig")
            .width(width)
            .selected_text(play_camera_rig_label(self.play_camera_rig()))
            .show_ui(ui, |ui| {
                for rig in PLAY_CAMERA_RIGS {
                    let changed =
                        ui.selectable_label(self.play_camera_rig() == rig, play_camera_rig_label(rig));
                    if changed.clicked() {
                        if let Err(err) = self.set_play_camera_rig(rig) {
                            tracing::error!(error = %err, rig = ?rig, "play camera rig switch failed");
                        }
                    }
                }
            });
    }

    fn show_play_toggle(
        &mut self,
        ui: &mut egui::Ui,
        width: f32,
        height: f32,
        dense: bool,
        compact: bool,
    ) {
        let running = self.play_running();
        let label = play_button_label(running, dense, compact);
        let button = egui::Button::new(
            RichText::new(label)
                .size(if dense {
                    12.0
                } else if compact {
                    14.0
                } else {
                    18.0
                })
                .color(TEXT),
        )
        .fill(if running {
            Color32::from_rgb(153, 63, 34)
        } else {
            Color32::from_rgb(143, 107, 48)
        })
        .stroke(Stroke::new(1.0, GOLD));
        if ui.add_sized([width, height], button).clicked() {
            if let Err(err) = self.toggle_playtest() {
                tracing::error!(error = %err, "playtest toggle failed");
            }
        }
    }
}

fn title_width(available: f32, dense: bool, compact: bool) -> f32 {
    if dense {
        48.0
    } else if compact {
        (available * 0.18).clamp(108.0, 170.0)
    } else {
        250.0
    }
}

fn play_width(dense: bool, compact: bool) -> f32 {
    if dense {
        58.0
    } else if compact {
        96.0
    } else {
        180.0
    }
}

fn play_button_label(running: bool, dense: bool, compact: bool) -> &'static str {
    match (running, dense, compact) {
        (true, true, _) => "Stop",
        (true, _, _) => "Stop",
        (false, true, _) => "Play",
        (false, _, true) => "Play >",
        (false, _, false) => "Playtest  >",
    }
}
