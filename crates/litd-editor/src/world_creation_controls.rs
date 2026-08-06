use egui::RichText;

use litd_editor::world_creation::{
    MAX_WORLD_DIMENSION_TILES, MAX_WORLD_LEVEL, MIN_WORLD_DIMENSION_TILES, MIN_WORLD_LEVEL,
};

use super::super::{ERROR, TEXT_DIM};

pub(super) fn text_field(ui: &mut egui::Ui, label: &str, value: &mut String, compact: bool) {
    if compact {
        ui.label(RichText::new(label).color(TEXT_DIM));
        ui.text_edit_singleline(value);
    } else {
        ui.horizontal(|ui| {
            ui.set_min_width(84.0);
            ui.label(RichText::new(label).color(TEXT_DIM));
            ui.text_edit_singleline(value);
        });
    }
}

pub(super) fn numeric_pair(ui: &mut egui::Ui, label: &str, width: &mut u32, height: &mut u32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(TEXT_DIM));
        ui.add(
            egui::DragValue::new(width)
                .speed(1)
                .range(MIN_WORLD_DIMENSION_TILES..=MAX_WORLD_DIMENSION_TILES),
        );
        ui.add(
            egui::DragValue::new(height)
                .speed(1)
                .range(MIN_WORLD_DIMENSION_TILES..=MAX_WORLD_DIMENSION_TILES),
        );
    });
}

pub(super) fn level_pair(ui: &mut egui::Ui, label: &str, cliff: &mut i16, water: &mut i16) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(TEXT_DIM));
        ui.add(
            egui::DragValue::new(cliff)
                .speed(1)
                .range(MIN_WORLD_LEVEL..=MAX_WORLD_LEVEL),
        );
        ui.add(
            egui::DragValue::new(water)
                .speed(1)
                .range(MIN_WORLD_LEVEL..=MAX_WORLD_LEVEL),
        );
    });
}
