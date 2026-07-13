//! #822 reality-FSV: item recipes + shops/marketplaces (buy/sell/stock/drop tables).
//!
//! Copies an `Item` object from a base template, applies a validated delta carrying the craft
//! recipe (ingredients + station), and upserts shop-stock and creep-drop gameplay tables with
//! buy/sell/stock/chance rows. Proven by reading the stored Aster document back. Three edges
//! (reserved-property reject, missing target, empty rows) prove the valve refuses bad data.

#[path = "object_fsv_shared.rs"]
mod shared;

use litd_editor::mcp_object_tools::{
    APPLY_OBJECT_DELTA_TOOL, COPY_BASE_OBJECT_TOOL, READ_OBJECT_DATA_TOOL,
    UPSERT_GAMEPLAY_TABLES_TOOL, call_mcp_object_tool, sample_issue919_document,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const ITEM_ID: &str = "item.issue822.mithril_shield";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Issue822Fsv {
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
        "LITD_ISSUE822_FSV_ROOT",
        "issue822_recipes_shops",
        "manual",
    )?;
    let document_path = root.join("shops-document.json");
    let item_ledger = root.join("shops-item-ledger.json");
    let recipe_ledger = root.join("shops-recipe-ledger.json");
    let tables_ledger = root.join("shops-tables-ledger.json");
    let report_path = root.join("issue822-recipes-shops-fsv-readback.json");

    let before = shared::document_state(&document_path);
    let item = call_mcp_object_tool(
        COPY_BASE_OBJECT_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": item_ledger,
            "ledger_id": "issue822-item-copy",
            "request_id": "issue822-item-copy",
            "requested_by": "litd-editor-issue822-fsv",
            "initial_document": sample_issue919_document(),
            "new_object_id": ITEM_ID,
            "rawcode": "I822",
            "base": {
                "base_object_id": "base.item.shield",
                "kind": "Item",
                "display_name": "Mithril Shield",
                "properties": {
                    "item.gold_cost": "350",
                    "item.slot": "offhand"
                }
            },
            "overrides": {}
        }),
    )?;
    let recipe = call_mcp_object_tool(
        APPLY_OBJECT_DELTA_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": recipe_ledger,
            "ledger_id": "issue822-recipe-delta",
            "request_id": "issue822-recipe-delta",
            "requested_by": "litd-editor-issue822-fsv",
            "initial_document": null,
            "object_id": ITEM_ID,
            "delta": {
                "set_kind": null,
                "upsert_properties": {
                    "recipe.ingredient.1": "item.iron_ingot",
                    "recipe.ingredient.2": "item.leather_strap",
                    "recipe.craft_station": "building.forge"
                },
                "remove_properties": []
            }
        }),
    )?;
    let tables = call_mcp_object_tool(
        UPSERT_GAMEPLAY_TABLES_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": tables_ledger,
            "ledger_id": "issue822-tables",
            "request_id": "issue822-tables",
            "requested_by": "litd-editor-issue822-fsv",
            "initial_document": null,
            "tables": [
                {
                    "table_id": "town_shop_stock",
                    "category": "shop",
                    "rows": [
                        { "row_id": "mithril_shield", "fields": { "stock_max": "3", "buy_price": "350", "sell_price": "175" } },
                        { "row_id": "healing_potion", "fields": { "stock_max": "10", "buy_price": "50", "sell_price": "25" } }
                    ]
                },
                {
                    "table_id": "forest_creep_drops",
                    "category": "drop",
                    "rows": [
                        { "row_id": "iron_ingot", "fields": { "from_mob": "mob.ore_golem", "chance_pct": "35" } },
                        { "row_id": "leather_strap", "fields": { "from_mob": "mob.dire_wolf", "chance_pct": "55" } }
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

    let item_count = shared::kind_count(&document_path, "Item");
    let table_count = shared::kind_count(&document_path, "GameplayTable");
    let ingredient_1 = shared::stored_property(&document_path, ITEM_ID, "recipe.ingredient.1");
    let buy_price = shared::stored_property(
        &document_path,
        "gameplay.table.town_shop_stock",
        "row.mithril_shield.buy_price",
    );
    let drop_chance = shared::stored_property(
        &document_path,
        "gameplay.table.forest_creep_drops",
        "row.iron_ingot.chance_pct",
    );
    assert!(item_count >= 1, "the crafted Item object must be stored");
    assert_eq!(table_count, 2, "shop-stock + creep-drop tables stored");
    assert_eq!(
        ingredient_1, "item.iron_ingot",
        "recipe ingredient readback"
    );
    assert_eq!(buy_price, "350", "shop buy price readback");
    assert_eq!(drop_chance, "35", "creep drop chance readback");

    let edges = vec![
        edge_reserved_reject(&root, &document_path),
        edge_missing_target(&root, &document_path),
        edge_empty_drop_table(&root, &document_path),
    ];

    let fsv = Issue822Fsv {
        issue: 822,
        capability: "item recipes + shops: stock, buy/sell, recipes, creep drop tables".into(),
        source_of_truth: json!({ "document": document_path, "item_ledger": item_ledger, "recipe_ledger": recipe_ledger, "tables_ledger": tables_ledger }),
        states: json!({ "before": before, "after": after }),
        happy_path: json!({ "copy_base_object": item, "apply_object_delta": recipe, "upsert_gameplay_tables": tables, "read_object_data": read }),
        proven: json!({ "item_count": item_count, "gameplay_table_count": table_count, "recipe.ingredient.1": ingredient_1, "town_shop_stock.mithril_shield.buy_price": buy_price, "forest_creep_drops.iron_ingot.chance_pct": drop_chance }),
        edges,
    };
    let report_sha = shared::write_and_verify_report(&fsv_run, &report_path, &fsv);
    println!(
        "issue822 recipes_shops_fsv report={} report_sha256={} item_ledger_sha256={} tables_ledger_sha256={} table_count={}",
        report_path.display(),
        report_sha,
        shared::ledger_sha256(&item),
        shared::ledger_sha256(&tables),
        table_count,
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
            "ledger_id": "issue822-reserved",
            "request_id": "issue822-reserved",
            "requested_by": "litd-editor-issue822-fsv",
            "initial_document": null,
            "object_id": ITEM_ID,
            "delta": { "set_kind": null, "upsert_properties": { "object.base_id": "item.hacked" }, "remove_properties": [] }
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
            "ledger_id": "issue822-missing",
            "request_id": "issue822-missing",
            "requested_by": "litd-editor-issue822-fsv",
            "initial_document": null,
            "object_id": "item.issue822.absent",
            "delta": { "set_kind": null, "upsert_properties": { "recipe.ingredient.1": "item.iron_ingot" }, "remove_properties": [] }
        }),
    )
    .expect_err("adding a recipe to an absent item must be rejected");
    json!({ "name": "missing_item_target", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}

fn edge_empty_drop_table(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-empty-drop-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        UPSERT_GAMEPLAY_TABLES_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue822-empty-drop",
            "request_id": "issue822-empty-drop",
            "requested_by": "litd-editor-issue822-fsv",
            "initial_document": null,
            "tables": [ { "table_id": "empty_drops", "category": "drop", "rows": [] } ]
        }),
    )
    .expect_err("a drop table with zero rows must be rejected");
    json!({ "name": "empty_drop_table", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}
