//! #826 reality-FSV: destructibles & doodads data editors.
//!
//! Copies both a `Destructible` object (hit points, armor, pathing) and a `Doodad` object
//! (animation, scale, roll) from base templates, then applies a validated delta to the
//! destructible. Both kinds are proven present by reading the stored Aster document back.
//! Three edges (reserved-property reject, duplicate doodad copy, invalid rawcode) prove the
//! valve refuses malformed destructible/doodad data.

#[path = "object_fsv_shared.rs"]
mod shared;

use litd_editor::mcp_object_tools::{
    APPLY_OBJECT_DELTA_TOOL, COPY_BASE_OBJECT_TOOL, READ_OBJECT_DATA_TOOL, call_mcp_object_tool,
    sample_issue919_document,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const DEST_ID: &str = "dest.issue826.oak_barricade";
const DOODAD_ID: &str = "doodad.issue826.stone_brazier";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Issue826Fsv {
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
        "LITD_ISSUE826_FSV_ROOT",
        "issue826_destructibles_doodads",
        "manual",
    )?;
    let document_path = root.join("dest-doodad-document.json");
    let dest_ledger = root.join("dest-copy-ledger.json");
    let doodad_ledger = root.join("doodad-copy-ledger.json");
    let delta_ledger = root.join("dest-delta-ledger.json");
    let report_path = root.join("issue826-destructibles-doodads-fsv-readback.json");

    let before = shared::document_state(&document_path);
    let destructible = call_mcp_object_tool(
        COPY_BASE_OBJECT_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": dest_ledger,
            "ledger_id": "issue826-dest-copy",
            "request_id": "issue826-dest-copy",
            "requested_by": "litd-editor-issue826-fsv",
            "initial_document": sample_issue919_document(),
            "new_object_id": DEST_ID,
            "rawcode": "D826",
            "base": {
                "base_object_id": "base.destructible.barricade",
                "kind": "Destructible",
                "display_name": "Oak Barricade",
                "properties": {
                    "dest.hit_points": "250",
                    "dest.armor": "5",
                    "dest.pathing": "blocks_ground"
                }
            },
            "overrides": {}
        }),
    )?;
    let doodad = call_mcp_object_tool(
        COPY_BASE_OBJECT_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": doodad_ledger,
            "ledger_id": "issue826-doodad-copy",
            "request_id": "issue826-doodad-copy",
            "requested_by": "litd-editor-issue826-fsv",
            "initial_document": null,
            "new_object_id": DOODAD_ID,
            "rawcode": "W826",
            "base": {
                "base_object_id": "base.doodad.brazier",
                "kind": "Doodad",
                "display_name": "Stone Brazier",
                "properties": {
                    "doodad.animation": "stand",
                    "doodad.scale": "1.25",
                    "doodad.max_roll": "0.30"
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
            "ledger_id": "issue826-dest-delta",
            "request_id": "issue826-dest-delta",
            "requested_by": "litd-editor-issue826-fsv",
            "initial_document": null,
            "object_id": DEST_ID,
            "delta": {
                "set_kind": null,
                "upsert_properties": { "dest.hit_points": "400", "dest.repair_gold": "60" },
                "remove_properties": []
            }
        }),
    )?;
    let read = call_mcp_object_tool(
        READ_OBJECT_DATA_TOOL,
        json!({ "document_path": document_path }),
    )?;
    let after = shared::document_state(&document_path);

    let dest_count = shared::kind_count(&document_path, "Destructible");
    let doodad_count = shared::kind_count(&document_path, "Doodad");
    let dest_hp = shared::stored_property(&document_path, DEST_ID, "dest.hit_points");
    let dest_pathing = shared::stored_property(&document_path, DEST_ID, "dest.pathing");
    let doodad_scale = shared::stored_property(&document_path, DOODAD_ID, "doodad.scale");
    assert_eq!(
        dest_count, 1,
        "exactly one Destructible object must be stored"
    );
    assert_eq!(doodad_count, 1, "exactly one Doodad object must be stored");
    assert_eq!(
        dest_hp, "400",
        "destructible hit points readback after delta"
    );
    assert_eq!(
        dest_pathing, "blocks_ground",
        "destructible pathing readback"
    );
    assert_eq!(doodad_scale, "1.25", "doodad scale readback");

    let edges = vec![
        edge_reserved_reject(&root, &document_path),
        edge_duplicate_doodad(&root, &document_path),
        edge_invalid_rawcode(&root, &document_path),
    ];

    let fsv = Issue826Fsv {
        issue: 826,
        capability: "destructibles + doodads data editors".into(),
        source_of_truth: json!({ "document": document_path, "dest_ledger": dest_ledger, "doodad_ledger": doodad_ledger, "delta_ledger": delta_ledger }),
        states: json!({ "before": before, "after": after }),
        happy_path: json!({ "copy_destructible": destructible, "copy_doodad": doodad, "apply_object_delta": delta, "read_object_data": read }),
        proven: json!({ "destructible_count": dest_count, "doodad_count": doodad_count, "dest.hit_points": dest_hp, "dest.pathing": dest_pathing, "doodad.scale": doodad_scale }),
        edges,
    };
    let report_sha = shared::write_and_verify_report(&fsv_run, &report_path, &fsv);
    println!(
        "issue826 destructibles_doodads_fsv report={} report_sha256={} dest_ledger_sha256={} doodad_ledger_sha256={} dest_count={} doodad_count={}",
        report_path.display(),
        report_sha,
        shared::ledger_sha256(&destructible),
        shared::ledger_sha256(&doodad),
        dest_count,
        doodad_count,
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
            "ledger_id": "issue826-reserved",
            "request_id": "issue826-reserved",
            "requested_by": "litd-editor-issue826-fsv",
            "initial_document": null,
            "object_id": DEST_ID,
            "delta": { "set_kind": null, "upsert_properties": {}, "remove_properties": ["object.category"] }
        }),
    )
    .expect_err("removing a reserved provenance property must be rejected");
    json!({ "name": "reserved_property_reject", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}

fn edge_duplicate_doodad(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-duplicate-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        COPY_BASE_OBJECT_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue826-duplicate",
            "request_id": "issue826-duplicate",
            "requested_by": "litd-editor-issue826-fsv",
            "initial_document": null,
            "new_object_id": DOODAD_ID,
            "rawcode": "W827",
            "base": {
                "base_object_id": "base.doodad.brazier",
                "kind": "Doodad",
                "display_name": "Stone Brazier",
                "properties": {}
            },
            "overrides": {}
        }),
    )
    .expect_err("copying onto an existing doodad id must be rejected");
    json!({ "name": "duplicate_doodad_copy", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}

fn edge_invalid_rawcode(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-rawcode-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        COPY_BASE_OBJECT_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue826-rawcode",
            "request_id": "issue826-rawcode",
            "requested_by": "litd-editor-issue826-fsv",
            "initial_document": null,
            "new_object_id": "dest.issue826.bad_rawcode",
            "rawcode": "DEST_TOO_LONG",
            "base": {
                "base_object_id": "base.destructible.barricade",
                "kind": "Destructible",
                "display_name": "Oak Barricade",
                "properties": {}
            },
            "overrides": {}
        }),
    )
    .expect_err("a rawcode that is not exactly four bytes must be rejected");
    json!({ "name": "invalid_rawcode", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}
