use egui::RichText;
use litd_editor::{
    mcp_trigger_tools::EcaGraph,
    trigger_editor::append_default_game_flag_condition,
};

use super::{EditorShellRuntime, GOOD, TEXT, node_details, ordered};

pub(super) fn condition_nodes(
    ui: &mut egui::Ui,
    runtime: &mut EditorShellRuntime,
    graph: &EcaGraph,
) {
    let mut append_requested = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Condition").size(12.0).strong().color(GOOD));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            append_requested = ui.small_button("Add game flag").clicked();
        });
    });
    for node in ordered(&graph.conditions) {
        ui.group(|ui| {
            ui.label(
                RichText::new(format!("{}  /  {}", node.operation, node.node_id))
                    .size(11.0)
                    .strong()
                    .color(TEXT),
            );
            node_details(ui, node);
        });
    }
    if append_requested {
        apply_condition_append(runtime, &graph.trigger_id);
    }
}

fn apply_condition_append(runtime: &mut EditorShellRuntime, trigger_id: &str) {
    match append_default_game_flag_condition(&mut runtime.trigger_editor_project, trigger_id) {
        Ok(condition) => {
            runtime.mark_trigger_editor_dirty();
            runtime.trigger_editor_last_action =
                format!("added condition {}", condition.node_id);
        }
        Err(error) => {
            runtime.trigger_editor_last_action = error.to_string();
            tracing::error!(
                trigger_id,
                error = %error,
                "trigger editor condition append failed"
            );
        }
    }
}
