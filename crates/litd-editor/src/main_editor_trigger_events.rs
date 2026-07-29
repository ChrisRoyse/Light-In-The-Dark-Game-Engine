use egui::RichText;
use litd_editor::{
    mcp_trigger_tools::{EcaGraph, EcaNode},
    trigger_editor::{
        TriggerEventPaletteKind, replace_default_trigger_event, set_unit_dies_event_unit,
    },
};

use super::{EditorShellRuntime, GOLD, TEXT, TEXT_DIM, node_details, ordered};

pub(super) fn event_nodes(ui: &mut egui::Ui, runtime: &mut EditorShellRuntime, graph: &EcaGraph) {
    let mut requested = None;
    let mut unit_edit = None;
    let unit_ids = runtime
        .trigger_editor_project
        .initial_units
        .keys()
        .cloned()
        .collect::<Vec<_>>();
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
            unit_dies_control(ui, node, &unit_ids, &mut unit_edit);
        });
    }
    if let Some(kind) = requested {
        apply_event_replacement(runtime, &graph.trigger_id, kind);
    }
    if let Some((node_id, unit_id)) = unit_edit {
        apply_unit_dies_edit(runtime, &graph.trigger_id, &node_id, &unit_id);
    }
}

fn unit_dies_control(
    ui: &mut egui::Ui,
    node: &EcaNode,
    unit_ids: &[String],
    requested: &mut Option<(String, String)>,
) {
    if node.operation != "unit_dies" {
        return;
    }
    let Some(current) = node.args.get("unit_id") else {
        return;
    };
    let mut selected = current.clone();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Target unit").size(10.0).color(TEXT_DIM));
        egui::ComboBox::from_id_salt(("trigger_event_unit", node.node_id.as_str()))
            .selected_text(&selected)
            .show_ui(ui, |ui| {
                for unit_id in unit_ids {
                    ui.selectable_value(&mut selected, unit_id.clone(), unit_id);
                }
            });
    });
    if selected != *current {
        *requested = Some((node.node_id.clone(), selected));
    }
}

fn apply_unit_dies_edit(
    runtime: &mut EditorShellRuntime,
    trigger_id: &str,
    node_id: &str,
    unit_id: &str,
) {
    match set_unit_dies_event_unit(
        &mut runtime.trigger_editor_project,
        trigger_id,
        node_id,
        unit_id,
    ) {
        Ok(true) => {
            runtime.mark_trigger_editor_dirty();
            runtime.trigger_editor_last_action = format!("set {node_id} target unit to {unit_id}");
        }
        Ok(false) => runtime.trigger_editor_last_action = format!("{node_id} target unchanged"),
        Err(error) => {
            runtime.trigger_editor_last_action = error.to_string();
            tracing::error!(
                trigger_id,
                node_id,
                unit_id,
                error = %error,
                "trigger editor Unit dies payload edit failed"
            );
        }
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
