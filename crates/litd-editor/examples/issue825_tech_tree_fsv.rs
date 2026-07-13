//! #825 reality-FSV: tech tree / requirements / dependency-equivalents / build prerequisites.
//!
//! Drives the REAL guarded object MCP tools to copy a `Tech` object from a base template and
//! then apply a validated property delta carrying the tech-tree edges: prerequisites
//! (`tech.requires`), dependency-equivalents (`tech.equivalents`), and build prerequisites
//! (`tech.build_prereq.*`). Every claim is proven by reading the stored Aster document back.
//!
//! Source of truth: the Calyx Aster object document + object-tool ledger written under the
//! FSV run directory. Three edges (reserved-property reject, missing target, invalid rawcode)
//! prove the lowering valve refuses bad tech data without mutating state.

#[path = "object_fsv_shared.rs"]
mod shared;

use litd_editor::mcp_object_tools::{
    APPLY_OBJECT_DELTA_TOOL, COPY_BASE_OBJECT_TOOL, READ_OBJECT_DATA_TOOL, call_mcp_object_tool,
    sample_issue919_document,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const OBJECT_ID: &str = "tech.issue825.fortified_keep";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Issue825Fsv {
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
        "LITD_ISSUE825_FSV_ROOT",
        "issue825_tech_tree",
        "manual",
    )?;
    let document_path = root.join("tech-document.json");
    let copy_ledger = root.join("tech-copy-ledger.json");
    let delta_ledger = root.join("tech-delta-ledger.json");
    let report_path = root.join("issue825-tech-tree-fsv-readback.json");

    let before = shared::document_state(&document_path);
    let copy = call_mcp_object_tool(
        COPY_BASE_OBJECT_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": copy_ledger,
            "ledger_id": "issue825-tech-copy",
            "request_id": "issue825-tech-copy",
            "requested_by": "litd-editor-issue825-fsv",
            "initial_document": sample_issue919_document(),
            "new_object_id": OBJECT_ID,
            "rawcode": "T825",
            "base": {
                "base_object_id": "base.tech.fortified_keep",
                "kind": "Tech",
                "display_name": "Fortified Keep",
                "properties": {
                    "tech.tier": "2",
                    "tech.researched_by": "building.keep"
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
            "ledger_id": "issue825-tech-delta",
            "request_id": "issue825-tech-delta",
            "requested_by": "litd-editor-issue825-fsv",
            "initial_document": null,
            "object_id": OBJECT_ID,
            "delta": {
                "set_kind": null,
                "upsert_properties": {
                    "tech.requires": "tech.masonry|building.town_hall",
                    "tech.equivalents": "building.keep|building.castle",
                    "tech.build_prereq.lumber": "200",
                    "tech.build_prereq.gold": "150"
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

    // Reality readback: the tech object exists with the exact tech-tree edges we stored.
    let tech_count = shared::kind_count(&document_path, "Tech");
    let requires = shared::stored_property(&document_path, OBJECT_ID, "tech.requires");
    let equivalents = shared::stored_property(&document_path, OBJECT_ID, "tech.equivalents");
    let build_prereq =
        shared::stored_property(&document_path, OBJECT_ID, "tech.build_prereq.lumber");
    assert_eq!(tech_count, 1, "exactly one Tech object must be stored");
    assert_eq!(
        requires, "tech.masonry|building.town_hall",
        "tech prerequisites readback"
    );
    assert_eq!(
        equivalents, "building.keep|building.castle",
        "dependency-equivalents readback"
    );
    assert_eq!(build_prereq, "200", "build prerequisite readback");

    let edges = vec![
        edge_reserved_reject(&root, &document_path),
        edge_missing_target(&root, &document_path),
        edge_invalid_rawcode(&root, &document_path),
    ];

    let fsv = Issue825Fsv {
        issue: 825,
        capability: "tech tree: prerequisites, dependency-equivalents, build prerequisites".into(),
        source_of_truth: json!({
            "document": document_path,
            "copy_ledger": copy_ledger,
            "delta_ledger": delta_ledger
        }),
        states: json!({ "before": before, "after": after }),
        happy_path: json!({ "copy_base_object": copy, "apply_object_delta": delta, "read_object_data": read }),
        proven: json!({
            "tech_count": tech_count,
            "tech.requires": requires,
            "tech.equivalents": equivalents,
            "tech.build_prereq.lumber": build_prereq
        }),
        edges,
    };
    let report_sha = shared::write_and_verify_report(&fsv_run, &report_path, &fsv);
    println!(
        "issue825 tech_tree_fsv report={} report_sha256={} document_sha256={} copy_ledger_sha256={} delta_ledger_sha256={} tech_count={}",
        report_path.display(),
        report_sha,
        shared::document_sha256(&copy),
        shared::ledger_sha256(&copy),
        shared::ledger_sha256(&delta),
        tech_count,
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
            "ledger_id": "issue825-reserved",
            "request_id": "issue825-reserved",
            "requested_by": "litd-editor-issue825-fsv",
            "initial_document": null,
            "object_id": OBJECT_ID,
            "delta": {
                "set_kind": null,
                "upsert_properties": {},
                "remove_properties": ["object.category"]
            }
        }),
    )
    .expect_err("removing a reserved provenance property must be rejected");
    json!({
        "name": "reserved_property_reject",
        "before": before,
        "after": shared::document_state(document_path),
        "error": error.to_string()
    })
}

fn edge_missing_target(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-missing-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        APPLY_OBJECT_DELTA_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue825-missing",
            "request_id": "issue825-missing",
            "requested_by": "litd-editor-issue825-fsv",
            "initial_document": null,
            "object_id": "tech.issue825.absent",
            "delta": {
                "set_kind": null,
                "upsert_properties": { "tech.requires": "tech.masonry" },
                "remove_properties": []
            }
        }),
    )
    .expect_err("applying a delta to an absent tech object must be rejected");
    json!({
        "name": "missing_tech_target",
        "before": before,
        "after": shared::document_state(document_path),
        "error": error.to_string()
    })
}

fn edge_invalid_rawcode(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-rawcode-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        COPY_BASE_OBJECT_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue825-rawcode",
            "request_id": "issue825-rawcode",
            "requested_by": "litd-editor-issue825-fsv",
            "initial_document": null,
            "new_object_id": "tech.issue825.bad_rawcode",
            "rawcode": "T8",
            "base": {
                "base_object_id": "base.tech.fortified_keep",
                "kind": "Tech",
                "display_name": "Fortified Keep",
                "properties": {}
            },
            "overrides": {}
        }),
    )
    .expect_err("a rawcode that is not exactly four bytes must be rejected");
    json!({
        "name": "invalid_rawcode",
        "before": before,
        "after": shared::document_state(document_path),
        "error": error.to_string()
    })
}
