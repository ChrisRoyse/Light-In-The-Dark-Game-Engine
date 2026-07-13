//! #823 reality-FSV: buffs/effects editor (status labels, auras, looping effects).
//!
//! Copies a `Buff` object from a base template, then applies a validated delta carrying the
//! buff's aura radius, status label, and looping-effect art. Proven by reading the stored
//! Aster document back. Three edges (reserved-property reject, missing target, duplicate copy)
//! prove the valve refuses malformed buff data without mutating state.

#[path = "object_fsv_shared.rs"]
mod shared;

use litd_editor::mcp_object_tools::{
    APPLY_OBJECT_DELTA_TOOL, COPY_BASE_OBJECT_TOOL, READ_OBJECT_DATA_TOOL, call_mcp_object_tool,
    sample_issue919_document,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const OBJECT_ID: &str = "buff.issue823.frost_aura";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Issue823Fsv {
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
        "LITD_ISSUE823_FSV_ROOT",
        "issue823_buffs_effects",
        "manual",
    )?;
    let document_path = root.join("buffs-document.json");
    let copy_ledger = root.join("buffs-copy-ledger.json");
    let delta_ledger = root.join("buffs-delta-ledger.json");
    let report_path = root.join("issue823-buffs-effects-fsv-readback.json");

    let before = shared::document_state(&document_path);
    let copy = call_mcp_object_tool(
        COPY_BASE_OBJECT_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": copy_ledger,
            "ledger_id": "issue823-buff-copy",
            "request_id": "issue823-buff-copy",
            "requested_by": "litd-editor-issue823-fsv",
            "initial_document": sample_issue919_document(),
            "new_object_id": OBJECT_ID,
            "rawcode": "B823",
            "base": {
                "base_object_id": "base.buff.frost_aura",
                "kind": "Buff",
                "display_name": "Frost Aura",
                "properties": {
                    "buff.is_positive": "false",
                    "buff.status_label": "Chilled"
                }
            },
            "overrides": {}
        }),
    )?;
    let delta = call_mcp_object_tool(
        APPLY_OBJECT_DELTA_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": delta_ledger,
            "ledger_id": "issue823-buff-delta",
            "request_id": "issue823-buff-delta",
            "requested_by": "litd-editor-issue823-fsv",
            "initial_document": null,
            "object_id": OBJECT_ID,
            "delta": {
                "set_kind": null,
                "upsert_properties": {
                    "buff.aura.radius": "300",
                    "buff.effect.loop_art": "abilities/spells/frostaura.mdl",
                    "buff.stack_max": "3"
                },
                "remove_properties": []
            }
        }),
    )?;
    let read = call_mcp_object_tool(
        READ_OBJECT_DATA_TOOL,
        json!({ "document_path": document_path }),
    )?;
    let after = shared::document_state(&document_path);

    let buff_count = shared::kind_count(&document_path, "Buff");
    let status_label = shared::stored_property(&document_path, OBJECT_ID, "buff.status_label");
    let aura_radius = shared::stored_property(&document_path, OBJECT_ID, "buff.aura.radius");
    let loop_art = shared::stored_property(&document_path, OBJECT_ID, "buff.effect.loop_art");
    assert_eq!(buff_count, 1, "exactly one Buff object must be stored");
    assert_eq!(status_label, "Chilled", "buff status label readback");
    assert_eq!(aura_radius, "300", "buff aura radius readback");
    assert_eq!(
        loop_art, "abilities/spells/frostaura.mdl",
        "looping effect art readback"
    );

    let edges = vec![
        edge_reserved_reject(&root, &document_path),
        edge_missing_target(&root, &document_path),
        edge_duplicate_copy(&root, &document_path),
    ];

    let fsv = Issue823Fsv {
        issue: 823,
        capability: "buffs/effects: status labels, auras, looping effects".into(),
        source_of_truth: json!({ "document": document_path, "copy_ledger": copy_ledger, "delta_ledger": delta_ledger }),
        states: json!({ "before": before, "after": after }),
        happy_path: json!({ "copy_base_object": copy, "apply_object_delta": delta, "read_object_data": read }),
        proven: json!({ "buff_count": buff_count, "buff.status_label": status_label, "buff.aura.radius": aura_radius, "buff.effect.loop_art": loop_art }),
        edges,
    };
    let report_sha = shared::write_and_verify_report(&fsv_run, &report_path, &fsv);
    println!(
        "issue823 buffs_effects_fsv report={} report_sha256={} copy_ledger_sha256={} delta_ledger_sha256={} buff_count={}",
        report_path.display(),
        report_sha,
        shared::ledger_sha256(&copy),
        shared::ledger_sha256(&delta),
        buff_count,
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
            "ledger_id": "issue823-reserved",
            "request_id": "issue823-reserved",
            "requested_by": "litd-editor-issue823-fsv",
            "initial_document": null,
            "object_id": OBJECT_ID,
            "delta": { "set_kind": null, "upsert_properties": {}, "remove_properties": ["object.display_name"] }
        }),
    )
    .expect_err("removing a reserved provenance property must be rejected");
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
            "ledger_id": "issue823-missing",
            "request_id": "issue823-missing",
            "requested_by": "litd-editor-issue823-fsv",
            "initial_document": null,
            "object_id": "buff.issue823.absent",
            "delta": { "set_kind": null, "upsert_properties": { "buff.aura.radius": "1" }, "remove_properties": [] }
        }),
    )
    .expect_err("editing an absent buff must be rejected");
    json!({ "name": "missing_buff_target", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}

fn edge_duplicate_copy(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-duplicate-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        COPY_BASE_OBJECT_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue823-duplicate",
            "request_id": "issue823-duplicate",
            "requested_by": "litd-editor-issue823-fsv",
            "initial_document": null,
            "new_object_id": OBJECT_ID,
            "rawcode": "B824",
            "base": {
                "base_object_id": "base.buff.frost_aura",
                "kind": "Buff",
                "display_name": "Frost Aura",
                "properties": {}
            },
            "overrides": {}
        }),
    )
    .expect_err("copying onto an existing object id must be rejected");
    json!({ "name": "duplicate_copy_target", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}
