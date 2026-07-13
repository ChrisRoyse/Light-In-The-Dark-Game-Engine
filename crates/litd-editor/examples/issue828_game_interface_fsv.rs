//! #828 reality-FSV: Game Interface editor (UI text/colors/icons/messages/command-card).
//!
//! The WC3 Game Interface is a set of global constants: UI strings, colors, icons, and the
//! command-card layout. UI strings/colors/icons/messages are stored on a `GameplayConstant`
//! object copied from a base template; the command-card button layout is stored as a gameplay
//! table. Proven by reading the stored Aster document back. Three edges (reserved-property
//! reject, missing target, empty command-card) prove the valve refuses malformed interface data.

#[path = "object_fsv_shared.rs"]
mod shared;

use litd_editor::mcp_object_tools::{
    APPLY_OBJECT_DELTA_TOOL, COPY_BASE_OBJECT_TOOL, READ_OBJECT_DATA_TOOL,
    UPSERT_GAMEPLAY_TABLES_TOOL, call_mcp_object_tool, sample_issue919_document,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const INTERFACE_ID: &str = "gameplay.interface.main";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Issue828Fsv {
    issue: u32,
    capability: String,
    source_of_truth: Value,
    states: Value,
    happy_path: Value,
    proven: Value,
    edges: Vec<Value>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_editor::fsv_support::ensure_project_root_env();
    litd_engine::init_logging();
    let (fsv_run, root) = litd_editor::fsv_support::artifact_dir_from_env(
        "LITD_ISSUE828_FSV_ROOT",
        "issue828_game_interface",
        "manual",
    )?;
    let document_path = root.join("interface-document.json");
    let copy_ledger = root.join("interface-copy-ledger.json");
    let delta_ledger = root.join("interface-delta-ledger.json");
    let card_ledger = root.join("interface-card-ledger.json");
    let report_path = root.join("issue828-game-interface-fsv-readback.json");

    let before = shared::document_state(&document_path);
    let interface = call_mcp_object_tool(
        COPY_BASE_OBJECT_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": copy_ledger,
            "ledger_id": "issue828-interface-copy",
            "request_id": "issue828-interface-copy",
            "requested_by": "litd-editor-issue828-fsv",
            "initial_document": sample_issue919_document(),
            "new_object_id": INTERFACE_ID,
            "rawcode": "F828",
            "base": {
                "base_object_id": "base.gameplay.interface",
                "kind": "GameplayConstant",
                "display_name": "Main Game Interface",
                "properties": {
                    "ui.text.upkeep": "High Upkeep",
                    "ui.color.gold": "ffcc00"
                }
            },
            "overrides": {}
        }),
    )?;
    let strings = call_mcp_object_tool(
        APPLY_OBJECT_DELTA_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": delta_ledger,
            "ledger_id": "issue828-interface-delta",
            "request_id": "issue828-interface-delta",
            "requested_by": "litd-editor-issue828-fsv",
            "initial_document": null,
            "object_id": INTERFACE_ID,
            "delta": {
                "set_kind": null,
                "upsert_properties": {
                    "ui.icon.attack": "icons/cmd/attack.blp",
                    "ui.message.defeat": "You have been defeated.",
                    "ui.color.mana": "3f6fff"
                },
                "remove_properties": []
            }
        }),
    )?;
    let command_card = call_mcp_object_tool(
        UPSERT_GAMEPLAY_TABLES_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": card_ledger,
            "ledger_id": "issue828-command-card",
            "request_id": "issue828-command-card",
            "requested_by": "litd-editor-issue828-fsv",
            "initial_document": null,
            "tables": [ {
                "table_id": "command_card",
                "category": "interface",
                "rows": [
                    { "row_id": "slot_0", "fields": { "ability": "ability.attack", "hotkey": "A", "col": "0", "row": "0" } },
                    { "row_id": "slot_1", "fields": { "ability": "ability.stop", "hotkey": "S", "col": "1", "row": "0" } },
                    { "row_id": "slot_11", "fields": { "ability": "ability.cancel", "hotkey": "Esc", "col": "3", "row": "2" } }
                ]
            } ]
        }),
    )?;
    let read = call_mcp_object_tool(
        READ_OBJECT_DATA_TOOL,
        json!({ "document_path": document_path }),
    )?;
    let after = shared::document_state(&document_path);

    let interface_count = shared::kind_count(&document_path, "GameplayConstant");
    let card_count = shared::kind_count(&document_path, "GameplayTable");
    let upkeep_text = shared::stored_property(&document_path, INTERFACE_ID, "ui.text.upkeep");
    let gold_color = shared::stored_property(&document_path, INTERFACE_ID, "ui.color.gold");
    let defeat_msg = shared::stored_property(&document_path, INTERFACE_ID, "ui.message.defeat");
    let attack_hotkey = shared::stored_property(
        &document_path,
        "gameplay.table.command_card",
        "row.slot_0.hotkey",
    );
    assert_eq!(
        interface_count, 1,
        "exactly one interface GameplayConstant must be stored"
    );
    assert_eq!(card_count, 1, "the command-card table must be stored");
    assert_eq!(upkeep_text, "High Upkeep", "UI upkeep text readback");
    assert_eq!(gold_color, "ffcc00", "UI gold color readback");
    assert_eq!(
        defeat_msg, "You have been defeated.",
        "UI defeat message readback"
    );
    assert_eq!(attack_hotkey, "A", "command-card slot 0 hotkey readback");

    let edges = vec![
        edge_reserved_reject(&root, &document_path),
        edge_missing_target(&root, &document_path),
        edge_empty_command_card(&root, &document_path),
    ];

    let fsv = Issue828Fsv {
        issue: 828,
        capability: "game interface: UI strings, colors, icons, messages, command-card".into(),
        source_of_truth: json!({ "document": document_path, "copy_ledger": copy_ledger, "delta_ledger": delta_ledger, "card_ledger": card_ledger }),
        states: json!({ "before": before, "after": after }),
        happy_path: json!({ "copy_base_object": interface, "apply_object_delta": strings, "upsert_gameplay_tables": command_card, "read_object_data": read }),
        proven: json!({ "interface_count": interface_count, "command_card_count": card_count, "ui.text.upkeep": upkeep_text, "ui.color.gold": gold_color, "ui.message.defeat": defeat_msg, "command_card.slot_0.hotkey": attack_hotkey }),
        edges,
    };
    let report_sha = shared::write_and_verify_report(&fsv_run, &report_path, &fsv);
    println!(
        "issue828 game_interface_fsv report={} report_sha256={} copy_ledger_sha256={} card_ledger_sha256={} interface_count={}",
        report_path.display(),
        report_sha,
        shared::ledger_sha256(&interface),
        shared::ledger_sha256(&command_card),
        interface_count,
    );
    Ok(())
}

fn edge_reserved_reject(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-reserved-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        APPLY_OBJECT_DELTA_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue828-reserved",
            "request_id": "issue828-reserved",
            "requested_by": "litd-editor-issue828-fsv",
            "initial_document": null,
            "object_id": INTERFACE_ID,
            "delta": { "set_kind": null, "upsert_properties": { "object.display_name": "Hacked" }, "remove_properties": [] }
        }),
    )
    .expect_err("upserting a reserved provenance property must be rejected");
    json!({ "name": "reserved_property_reject", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}

fn edge_missing_target(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-missing-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        APPLY_OBJECT_DELTA_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue828-missing",
            "request_id": "issue828-missing",
            "requested_by": "litd-editor-issue828-fsv",
            "initial_document": null,
            "object_id": "gameplay.interface.absent",
            "delta": { "set_kind": null, "upsert_properties": { "ui.text.upkeep": "x" }, "remove_properties": [] }
        }),
    )
    .expect_err("editing an absent interface object must be rejected");
    json!({ "name": "missing_interface_target", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}

fn edge_empty_command_card(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-empty-card-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        UPSERT_GAMEPLAY_TABLES_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue828-empty-card",
            "request_id": "issue828-empty-card",
            "requested_by": "litd-editor-issue828-fsv",
            "initial_document": null,
            "tables": [ { "table_id": "empty_card", "category": "interface", "rows": [] } ]
        }),
    )
    .expect_err("a command-card table with zero rows must be rejected");
    json!({ "name": "empty_command_card", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}
