use egui::RichText;
use litd_editor::{
    mcp_trigger_tools::EcaGraph,
    trigger_editor::{TriggerEventPaletteKind, replace_default_trigger_event},
};

use super::{EditorShellRuntime, GOLD, TEXT, node_details, ordered};

pub(super) fn event_nodes(
    ui: &mut egui::Ui,
    runtime: &mut EditorShellRuntime,
    graph: &EcaGraph,
) {
    let mut requested = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new("Event").size(12.0).strong().color(GOLD));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.menu_button("Set event", |ui| {
                if ui.button("Unit dies").clicked() {
                    requested = Some(TriggerEventPaletteKind::UnitDies);
                }
                if ui.button("Map initialization").clicked() {
                    requested = Some(TriggerEventPaletteKind::MapInitialization);
                }
            });
        });
    });
    for node in ordered(&graph.events) {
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
    if let Some(kind) = requested {
        apply_event_replacement(runtime, &graph.trigger_id, kind);
    }
}

fn apply_event_replacement(
    runtime: &mut EditorShellRuntime,
    trigger_id: &str,
    kind: TriggerEventPaletteKind,
) {
    match replace_default_trigger_event(&mut runtime.trigger_editor_project, trigger_id, kind) {
        Ok(true) => {
            runtime.mark_trigger_editor_dirty();
            runtime.trigger_editor_last_action = format!("set event to {}", kind.operation());
        }
        Ok(false) => {
            runtime.trigger_editor_last_action = format!("event already {}", kind.operation());
        }
        Err(error) => {
            runtime.trigger_editor_last_action = error.to_string();
            tracing::error!(
                trigger_id,
                ?kind,
                error = %error,
                "trigger editor event replacement failed"
            );
        }
    }
}
