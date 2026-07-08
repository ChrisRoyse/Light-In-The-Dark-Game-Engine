use egui::RichText;
use litd_editor::object_manager::{
    ObjectManagerEntry, build_object_manager_index, find_references, search_entries,
};

use super::main_editor_frame::panel_width;
use super::*;

impl EditorShellRuntime {
    pub(super) fn object_manager_panel(&mut self, ui: &mut egui::Ui) {
        let index = match build_object_manager_index(&self.object_manager_project) {
            Ok(index) => index,
            Err(error) => {
                ui.label(RichText::new(format!("Object Manager error: {error}")).color(ERROR));
                return;
            }
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new("Object Manager").strong().color(TEXT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} entries", index.entries.len()))
                        .size(11.0)
                        .color(TEXT_DIM),
                );
            });
        });
        ui.label(
            RichText::new(format!(
                "Units {}  Abilities {}  Triggers {}  Regions {}  Assets {}",
                count(&index.counts, "unit"),
                count(&index.counts, "ability"),
                count(&index.counts, "triggers"),
                count(&index.counts, "regions"),
                count(&index.counts, "assets")
            ))
            .size(11.0)
            .color(TEXT_DIM),
        );
        ui.add_sized(
            [panel_width(ui), 24.0],
            egui::TextEdit::singleline(&mut self.object_manager_query).hint_text("Search"),
        );
        let results = results(&index.entries, &self.object_manager_query);
        egui::ScrollArea::vertical()
            .id_salt("object_manager_results")
            .max_height(86.0)
            .show(ui, |ui| {
                for entry in results.iter().take(8) {
                    let selected = self.object_manager_selected_id == entry.id;
                    let label = format!(
                        "{}  /  {}  refs={}",
                        entry.kind, entry.label, entry.reference_count
                    );
                    if ui.selectable_label(selected, label).clicked() {
                        self.object_manager_selected_id = entry.id.clone();
                    }
                }
            });
        if !index
            .entries
            .iter()
            .any(|entry| entry.id == self.object_manager_selected_id)
            && let Some(entry) = results.first()
        {
            self.object_manager_selected_id = entry.id.clone();
        }
        let refs = find_references(&index, &self.object_manager_selected_id);
        ui.label(
            RichText::new(format!("References: {}", self.object_manager_selected_id))
                .size(11.0)
                .strong()
                .color(GOLD),
        );
        if refs.is_empty() {
            ui.label(RichText::new("No references").size(11.0).color(TEXT_DIM));
        } else {
            for reference in refs.iter().take(4) {
                ui.label(
                    RichText::new(format!("{} / {}", reference.source_id, reference.field))
                        .size(10.0)
                        .color(TEXT_DIM),
                );
            }
        }
        let orphan_text = if index.orphan_ids.is_empty() {
            "Orphans: none".to_string()
        } else {
            format!("Orphans: {}", index.orphan_ids.join(","))
        };
        ui.label(RichText::new(orphan_text).size(10.0).color(TEXT_DIM));
    }
}

fn results(entries: &[ObjectManagerEntry], query: &str) -> Vec<ObjectManagerEntry> {
    if query.trim().is_empty() {
        entries.iter().take(8).cloned().collect()
    } else {
        let index = litd_editor::object_manager::ObjectManagerIndex {
            counts: Default::default(),
            entries: entries.to_vec(),
            references: Vec::new(),
            orphan_ids: Vec::new(),
            fingerprint: String::new(),
        };
        search_entries(&index, query, 8)
    }
}

fn count(counts: &std::collections::BTreeMap<String, usize>, key: &str) -> usize {
    counts.get(key).copied().unwrap_or(0)
}
