use egui::RichText;
use litd_editor::{
    mcp_trigger_tools::{EcaGraph, EcaNode},
    trigger_editor::{
        TriggerEditorVariableType, append_default_game_flag_condition,
        set_game_flag_condition_variable,
    },
};

use super::{EditorShellRuntime, GOOD, TEXT, TEXT_DIM, node_details, ordered};

pub(super) fn condition_nodes(
    ui: &mut egui::Ui,
    runtime: &mut EditorShellRuntime,
    graph: &EcaGraph,
) {
    let mut append_requested = false;
    let mut flag_edit = None;
    let flag_names = runtime
        .trigger_editor_project
        .variables
        .values()
        .filter(|variable| {
            variable.value_type == TriggerEditorVariableType::Boolean
                && variable.array_values.is_empty()
        })
        .map(|variable| variable.name.clone())
        .collect::<Vec<_>>();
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
            game_flag_control(ui, node, &flag_names, &mut flag_edit);
        });
    }
    if append_requested {
        apply_condition_append(runtime, &graph.trigger_id);
    }
    if let Some((node_id, variable_name)) = flag_edit {
        apply_game_flag_edit(runtime, &graph.trigger_id, &node_id, &variable_name);
    }
}

fn game_flag_control(
    ui: &mut egui::Ui,
    node: &EcaNode,
    flag_names: &[String],
    requested: &mut Option<(String, String)>,
) {
    if node.operation != "game_flag_true" {
        return;
    }
    let Some(current) = node.args.get("flag") else {
        return;
    };
    let mut selected = current.clone();
    ui.horizontal(|ui| {
        ui.label(RichText::new("Boolean flag").size(10.0).color(TEXT_DIM));
        egui::ComboBox::from_id_salt(("trigger_condition_flag", node.node_id.as_str()))
            .selected_text(&selected)
            .show_ui(ui, |ui| {
                for flag_name in flag_names {
                    ui.selectable_value(&mut selected, flag_name.clone(), flag_name);
                }
            });
    });
    if selected != *current {
        *requested = Some((node.node_id.clone(), selected));
    }
}

fn apply_game_flag_edit(
    runtime: &mut EditorShellRuntime,
    trigger_id: &str,
    node_id: &str,
    variable_name: &str,
) {
    match set_game_flag_condition_variable(
        &mut runtime.trigger_editor_project,
        trigger_id,
        node_id,
        variable_name,
    ) {
        Ok(true) => {
            runtime.mark_trigger_editor_dirty();
            runtime.trigger_editor_last_action =
                format!("set {node_id} Boolean flag to {variable_name}");
        }
        Ok(false) => runtime.trigger_editor_last_action = format!("{node_id} flag unchanged"),
        Err(error) => {
            runtime.trigger_editor_last_action = error.to_string();
            tracing::error!(
                trigger_id,
                node_id,
                variable_name,
                error = %error,
                "trigger editor game flag payload edit failed"
            );
        }
    }
}

fn apply_condition_append(runtime: &mut EditorShellRuntime, trigger_id: &str) {
    match append_default_game_flag_condition(&mut runtime.trigger_editor_project, trigger_id) {
        Ok(condition) => {
            runtime.mark_trigger_editor_dirty();
            runtime.trigger_editor_last_action = format!("added condition {}", condition.node_id);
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
