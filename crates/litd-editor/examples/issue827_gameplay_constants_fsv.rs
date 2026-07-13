//! #827 reality-FSV: Gameplay Constants editor (XP curve, day length, hero defaults, drop rates).
//!
//! Hero defaults are stored as a `GameplayConstant` object copied from a base template; the XP
//! curve, day/night length, and drop rates are stored as validated gameplay tables. Every
//! value is proven by reading the stored Aster document back. Three edges (empty rows,
//! duplicate table id, missing constant target) prove the valve rejects malformed constants.

#[path = "object_fsv_shared.rs"]
mod shared;

use litd_editor::mcp_object_tools::{
    COPY_BASE_OBJECT_TOOL, READ_OBJECT_DATA_TOOL, UPSERT_GAMEPLAY_TABLES_TOOL,
    call_mcp_object_tool, sample_issue919_document,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const CONST_ID: &str = "gameplay.const.hero_defaults";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Issue827Fsv {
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
        "LITD_ISSUE827_FSV_ROOT",
        "issue827_gameplay_constants",
        "manual",
    )?;
    let document_path = root.join("constants-document.json");
    let const_ledger = root.join("constants-copy-ledger.json");
    let tables_ledger = root.join("constants-tables-ledger.json");
    let report_path = root.join("issue827-gameplay-constants-fsv-readback.json");

    let before = shared::document_state(&document_path);
    let hero_defaults = call_mcp_object_tool(
        COPY_BASE_OBJECT_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": const_ledger,
            "ledger_id": "issue827-const-copy",
            "request_id": "issue827-const-copy",
            "requested_by": "litd-editor-issue827-fsv",
            "initial_document": sample_issue919_document(),
            "new_object_id": CONST_ID,
            "rawcode": "G827",
            "base": {
                "base_object_id": "base.gameplay.constants",
                "kind": "GameplayConstant",
                "display_name": "Hero Defaults",
                "properties": {
                    "const.hero.start_gold": "750",
                    "const.hero.start_level": "1",
                    "const.hero.max_level": "10"
                }
            },
            "overrides": {}
        }),
    )?;
    let tables = call_mcp_object_tool(
        UPSERT_GAMEPLAY_TABLES_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": tables_ledger,
            "ledger_id": "issue827-tables",
            "request_id": "issue827-tables",
            "requested_by": "litd-editor-issue827-fsv",
            "initial_document": null,
            "tables": [
                {
                    "table_id": "xp_curve",
                    "category": "progression",
                    "rows": [
                        { "row_id": "level_1", "fields": { "xp_required": "0" } },
                        { "row_id": "level_2", "fields": { "xp_required": "200" } },
                        { "row_id": "level_3", "fields": { "xp_required": "500" } }
                    ]
                },
                {
                    "table_id": "day_night_cycle",
                    "category": "environment",
                    "rows": [
                        { "row_id": "day", "fields": { "length_seconds": "480" } },
                        { "row_id": "night", "fields": { "length_seconds": "360" } }
                    ]
                },
                {
                    "table_id": "drop_rates",
                    "category": "loot",
                    "rows": [
                        { "row_id": "common", "fields": { "chance_pct": "60" } },
                        { "row_id": "rare", "fields": { "chance_pct": "30" } },
                        { "row_id": "epic", "fields": { "chance_pct": "10" } }
                    ]
                }
            ]
        }),
    )?;
    let read = call_mcp_object_tool(
        READ_OBJECT_DATA_TOOL,
        json!({ "document_path": document_path }),
    )?;
    let after = shared::document_state(&document_path);

    let const_count = shared::kind_count(&document_path, "GameplayConstant");
    let table_count = shared::kind_count(&document_path, "GameplayTable");
    let start_gold = shared::stored_property(&document_path, CONST_ID, "const.hero.start_gold");
    let xp_level_2 = shared::stored_property(
        &document_path,
        "gameplay.table.xp_curve",
        "row.level_2.xp_required",
    );
    let day_length = shared::stored_property(
        &document_path,
        "gameplay.table.day_night_cycle",
        "row.day.length_seconds",
    );
    let epic_drop = shared::stored_property(
        &document_path,
        "gameplay.table.drop_rates",
        "row.epic.chance_pct",
    );
    assert_eq!(const_count, 1, "exactly one GameplayConstant object");
    assert_eq!(
        table_count, 3,
        "xp_curve + day_night_cycle + drop_rates stored"
    );
    assert_eq!(start_gold, "750", "hero default start gold readback");
    assert_eq!(xp_level_2, "200", "xp curve level 2 readback");
    assert_eq!(day_length, "480", "day length readback");
    assert_eq!(epic_drop, "10", "epic drop rate readback");

    let edges = vec![
        edge_empty_rows(&root, &document_path),
        edge_duplicate_table(&root, &document_path),
        edge_missing_constant(&root, &document_path),
    ];

    let fsv = Issue827Fsv {
        issue: 827,
        capability: "gameplay constants: XP curve, day length, hero defaults, drop rates".into(),
        source_of_truth: json!({ "document": document_path, "const_ledger": const_ledger, "tables_ledger": tables_ledger }),
        states: json!({ "before": before, "after": after }),
        happy_path: json!({ "copy_base_object": hero_defaults, "upsert_gameplay_tables": tables, "read_object_data": read }),
        proven: json!({
            "gameplay_constant_count": const_count,
            "gameplay_table_count": table_count,
            "const.hero.start_gold": start_gold,
            "xp_curve.level_2.xp_required": xp_level_2,
            "day_night_cycle.day.length_seconds": day_length,
            "drop_rates.epic.chance_pct": epic_drop
        }),
        edges,
    };
    let report_sha = shared::write_and_verify_report(&fsv_run, &report_path, &fsv);
    println!(
        "issue827 gameplay_constants_fsv report={} report_sha256={} const_ledger_sha256={} tables_ledger_sha256={} table_count={}",
        report_path.display(),
        report_sha,
        shared::ledger_sha256(&hero_defaults),
        shared::ledger_sha256(&tables),
        table_count,
    );
    Ok(())
}

fn edge_empty_rows(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-empty-rows-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        UPSERT_GAMEPLAY_TABLES_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue827-empty-rows",
            "request_id": "issue827-empty-rows",
            "requested_by": "litd-editor-issue827-fsv",
            "initial_document": null,
            "tables": [ { "table_id": "broken_curve", "category": "progression", "rows": [] } ]
        }),
    )
    .expect_err("a gameplay table with zero rows must be rejected");
    json!({ "name": "empty_rows", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}

fn edge_duplicate_table(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-duplicate-table-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        UPSERT_GAMEPLAY_TABLES_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue827-duplicate-table",
            "request_id": "issue827-duplicate-table",
            "requested_by": "litd-editor-issue827-fsv",
            "initial_document": null,
            "tables": [
                { "table_id": "xp_curve", "category": "progression", "rows": [ { "row_id": "level_1", "fields": { "xp_required": "0" } } ] },
                { "table_id": "xp_curve", "category": "progression", "rows": [ { "row_id": "level_1", "fields": { "xp_required": "1" } } ] }
            ]
        }),
    )
    .expect_err("two tables sharing a table_id in one call must be rejected");
    json!({ "name": "duplicate_table_id", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}

fn edge_missing_constant(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-missing-constant-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        "litd.editor.objects.apply_object_delta",
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue827-missing-constant",
            "request_id": "issue827-missing-constant",
            "requested_by": "litd-editor-issue827-fsv",
            "initial_document": null,
            "object_id": "gameplay.const.absent",
            "delta": { "set_kind": null, "upsert_properties": { "const.hero.start_gold": "999" }, "remove_properties": [] }
        }),
    )
    .expect_err("editing an absent gameplay constant must be rejected");
    json!({ "name": "missing_constant_target", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}
