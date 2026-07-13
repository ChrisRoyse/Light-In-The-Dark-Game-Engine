//! #824 reality-FSV: upgrades (leveled stat upgrades + tech requirements).
//!
//! Copies an `Upgrade` object from a base template, applies a validated delta carrying the
//! per-level stat bonuses and the tech requirement, and upserts a per-level cost table. Proven
//! by reading the stored Aster document back. Three edges (no-op delta, missing target,
//! reserved-property reject) prove the valve refuses malformed upgrade data.

#[path = "object_fsv_shared.rs"]
mod shared;

use litd_editor::mcp_object_tools::{
    APPLY_OBJECT_DELTA_TOOL, COPY_BASE_OBJECT_TOOL, READ_OBJECT_DATA_TOOL,
    UPSERT_GAMEPLAY_TABLES_TOOL, call_mcp_object_tool, sample_issue919_document,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const OBJECT_ID: &str = "upgrade.issue824.iron_plating";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Issue824Fsv {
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
        "LITD_ISSUE824_FSV_ROOT",
        "issue824_upgrades",
        "manual",
    )?;
    let document_path = root.join("upgrades-document.json");
    let copy_ledger = root.join("upgrades-copy-ledger.json");
    let delta_ledger = root.join("upgrades-delta-ledger.json");
    let cost_ledger = root.join("upgrades-cost-ledger.json");
    let report_path = root.join("issue824-upgrades-fsv-readback.json");

    let before = shared::document_state(&document_path);
    let copy = call_mcp_object_tool(
        COPY_BASE_OBJECT_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": copy_ledger,
            "ledger_id": "issue824-upgrade-copy",
            "request_id": "issue824-upgrade-copy",
            "requested_by": "litd-editor-issue824-fsv",
            "initial_document": sample_issue919_document(),
            "new_object_id": OBJECT_ID,
            "rawcode": "U824",
            "base": {
                "base_object_id": "base.upgrade.iron_plating",
                "kind": "Upgrade",
                "display_name": "Iron Plating",
                "properties": {
                    "upgrade.max_level": "3",
                    "upgrade.applies_to": "unit.footman"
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
            "ledger_id": "issue824-upgrade-delta",
            "request_id": "issue824-upgrade-delta",
            "requested_by": "litd-editor-issue824-fsv",
            "initial_document": null,
            "object_id": OBJECT_ID,
            "delta": {
                "set_kind": null,
                "upsert_properties": {
                    "upgrade.level.1.armor_bonus": "2",
                    "upgrade.level.2.armor_bonus": "4",
                    "upgrade.level.3.armor_bonus": "6",
                    "upgrade.requires_tech": "tech.blacksmith"
                },
                "remove_properties": []
            }
        }),
    )?;
    let costs = call_mcp_object_tool(
        UPSERT_GAMEPLAY_TABLES_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": cost_ledger,
            "ledger_id": "issue824-upgrade-costs",
            "request_id": "issue824-upgrade-costs",
            "requested_by": "litd-editor-issue824-fsv",
            "initial_document": null,
            "tables": [ {
                "table_id": "iron_plating_costs",
                "category": "upgrade_costs",
                "rows": [
                    { "row_id": "level_1", "fields": { "gold": "100", "lumber": "50" } },
                    { "row_id": "level_2", "fields": { "gold": "150", "lumber": "75" } },
                    { "row_id": "level_3", "fields": { "gold": "200", "lumber": "100" } }
                ]
            } ]
        }),
    )?;
    let read = call_mcp_object_tool(
        READ_OBJECT_DATA_TOOL,
        json!({ "document_path": document_path }),
    )?;
    let after = shared::document_state(&document_path);

    let upgrade_count = shared::kind_count(&document_path, "Upgrade");
    let level_2_bonus =
        shared::stored_property(&document_path, OBJECT_ID, "upgrade.level.2.armor_bonus");
    let requires_tech = shared::stored_property(&document_path, OBJECT_ID, "upgrade.requires_tech");
    let level_3_gold = shared::stored_property(
        &document_path,
        "gameplay.table.iron_plating_costs",
        "row.level_3.gold",
    );
    assert_eq!(
        upgrade_count, 1,
        "exactly one Upgrade object must be stored"
    );
    assert_eq!(level_2_bonus, "4", "level 2 armor bonus readback");
    assert_eq!(
        requires_tech, "tech.blacksmith",
        "upgrade tech requirement readback"
    );
    assert_eq!(level_3_gold, "200", "level 3 gold cost readback");

    let edges = vec![
        edge_noop_delta(&root, &document_path),
        edge_missing_target(&root, &document_path),
        edge_reserved_reject(&root, &document_path),
    ];

    let fsv = Issue824Fsv {
        issue: 824,
        capability: "upgrades: leveled stat upgrades + tech requirements".into(),
        source_of_truth: json!({ "document": document_path, "copy_ledger": copy_ledger, "delta_ledger": delta_ledger, "cost_ledger": cost_ledger }),
        states: json!({ "before": before, "after": after }),
        happy_path: json!({ "copy_base_object": copy, "apply_object_delta": delta, "upsert_gameplay_tables": costs, "read_object_data": read }),
        proven: json!({ "upgrade_count": upgrade_count, "upgrade.level.2.armor_bonus": level_2_bonus, "upgrade.requires_tech": requires_tech, "iron_plating_costs.level_3.gold": level_3_gold }),
        edges,
    };
    let report_sha = shared::write_and_verify_report(&fsv_run, &report_path, &fsv);
    println!(
        "issue824 upgrades_fsv report={} report_sha256={} copy_ledger_sha256={} delta_ledger_sha256={} cost_ledger_sha256={} upgrade_count={}",
        report_path.display(),
        report_sha,
        shared::ledger_sha256(&copy),
        shared::ledger_sha256(&delta),
        shared::ledger_sha256(&costs),
        upgrade_count,
    );
    Ok(())
}

fn edge_noop_delta(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-noop-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        APPLY_OBJECT_DELTA_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue824-noop",
            "request_id": "issue824-noop",
            "requested_by": "litd-editor-issue824-fsv",
            "initial_document": null,
            "object_id": OBJECT_ID,
            "delta": { "set_kind": null, "upsert_properties": { "upgrade.requires_tech": "tech.blacksmith" }, "remove_properties": [] }
        }),
    )
    .expect_err("a delta that changes nothing must be rejected");
    json!({ "name": "noop_delta", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}

fn edge_missing_target(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-missing-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        APPLY_OBJECT_DELTA_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue824-missing",
            "request_id": "issue824-missing",
            "requested_by": "litd-editor-issue824-fsv",
            "initial_document": null,
            "object_id": "upgrade.issue824.absent",
            "delta": { "set_kind": null, "upsert_properties": { "upgrade.max_level": "5" }, "remove_properties": [] }
        }),
    )
    .expect_err("editing an absent upgrade must be rejected");
    json!({ "name": "missing_upgrade_target", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}

fn edge_reserved_reject(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-reserved-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        APPLY_OBJECT_DELTA_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue824-reserved",
            "request_id": "issue824-reserved",
            "requested_by": "litd-editor-issue824-fsv",
            "initial_document": null,
            "object_id": OBJECT_ID,
            "delta": { "set_kind": null, "upsert_properties": { "object.rawcode": "ZZZZ" }, "remove_properties": [] }
        }),
    )
    .expect_err("upserting a reserved provenance property must be rejected");
    json!({ "name": "reserved_property_reject", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}
