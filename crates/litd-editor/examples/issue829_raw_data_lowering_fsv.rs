//! #829 reality-FSV: raw-data view + copy-from-base + Lower* validation (the lowering valve).
//!
//! Proves the three faces of the lowering valve against reality:
//!   1. copy-from-base: a custom object is derived from a base template, and the store injects
//!      the provenance keys (`object.base_id`, `object.rawcode`, `object.display_name`,
//!      `object.category`) that lower it into fingerprinted litd/data.
//!   2. raw-data view: `read_object_data` returns the full stored rows straight from the Aster
//!      document, including the injected provenance and the 16-hex document fingerprint.
//!   3. Lower* validation: the valve rejects a non-four-byte rawcode, a reserved provenance key
//!      supplied in overrides, and a reserved-key removal in a delta -- without mutating state.

#[path = "object_fsv_shared.rs"]
mod shared;

use litd_editor::mcp_object_tools::{
    APPLY_OBJECT_DELTA_TOOL, COPY_BASE_OBJECT_TOOL, READ_OBJECT_DATA_TOOL, call_mcp_object_tool,
    sample_issue919_document,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const OBJECT_ID: &str = "unit.issue829.custom_from_base";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Issue829Fsv {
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
        "LITD_ISSUE829_FSV_ROOT",
        "issue829_raw_data_lowering",
        "manual",
    )?;
    let document_path = root.join("raw-data-document.json");
    let copy_ledger = root.join("raw-data-copy-ledger.json");
    let report_path = root.join("issue829-raw-data-lowering-fsv-readback.json");

    let before = shared::document_state(&document_path);
    // (1) copy-from-base: derive a custom object from a base template with an override.
    let copy = call_mcp_object_tool(
        COPY_BASE_OBJECT_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": copy_ledger,
            "ledger_id": "issue829-copy",
            "request_id": "issue829-copy",
            "requested_by": "litd-editor-issue829-fsv",
            "initial_document": sample_issue919_document(),
            "new_object_id": OBJECT_ID,
            "rawcode": "R829",
            "base": {
                "base_object_id": "base.unit.footman",
                "kind": "Unit",
                "display_name": "Veteran Footman",
                "properties": { "stats.hit_points": "500", "stats.move_speed": "270" }
            },
            "overrides": { "stats.hit_points": "620" }
        }),
    )?;
    // (2) raw-data view: read the stored rows straight from the Aster document.
    let read = call_mcp_object_tool(
        READ_OBJECT_DATA_TOOL,
        json!({ "document_path": document_path }),
    )?;
    let after = shared::document_state(&document_path);

    // Reality readback: the copy-from-base lowered the object with its provenance, and the
    // override won over the base value.
    let base_id = shared::stored_property(&document_path, OBJECT_ID, "object.base_id");
    let rawcode = shared::stored_property(&document_path, OBJECT_ID, "object.rawcode");
    let display_name = shared::stored_property(&document_path, OBJECT_ID, "object.display_name");
    let category = shared::stored_property(&document_path, OBJECT_ID, "object.category");
    let hit_points = shared::stored_property(&document_path, OBJECT_ID, "stats.hit_points");
    let move_speed = shared::stored_property(&document_path, OBJECT_ID, "stats.move_speed");
    assert_eq!(base_id, "base.unit.footman", "provenance base id lowered");
    assert_eq!(rawcode, "R829", "provenance rawcode lowered");
    assert_eq!(
        display_name, "Veteran Footman",
        "provenance display name lowered"
    );
    assert_eq!(category, "Unit", "provenance category lowered");
    assert_eq!(hit_points, "620", "override value won over base value");
    assert_eq!(move_speed, "270", "base value carried through");

    // The raw-data view carries the fingerprint that the document was lowered to.
    let readback = read
        .document_readback
        .as_ref()
        .expect("read_object_data must return the raw document readback");
    let fingerprint = readback.document_fingerprint.clone();
    let raw_object_count = readback.object_count;
    let typed_rows = readback.typed_object_rows;
    assert_eq!(
        fingerprint.len(),
        16,
        "document fingerprint must be the 16-hex litd_hash lowering digest"
    );
    assert!(
        fingerprint.bytes().all(|b| b.is_ascii_hexdigit()),
        "document fingerprint must be hex"
    );
    assert!(
        raw_object_count >= 2,
        "raw-data view exposes the seed object plus the custom-from-base object"
    );

    let edges = vec![
        edge_bad_rawcode(&root, &document_path),
        edge_reserved_override(&root, &document_path),
        edge_reserved_removal(&root, &document_path),
    ];

    let fsv = Issue829Fsv {
        issue: 829,
        capability: "raw-data view + copy-from-base + Lower* validation (lowering valve)".into(),
        source_of_truth: json!({ "document": document_path, "copy_ledger": copy_ledger }),
        states: json!({ "before": before, "after": after }),
        happy_path: json!({ "copy_from_base": copy, "raw_data_view": read }),
        proven: json!({
            "object.base_id": base_id,
            "object.rawcode": rawcode,
            "object.display_name": display_name,
            "object.category": category,
            "stats.hit_points_override_won": hit_points,
            "stats.move_speed_from_base": move_speed,
            "document_fingerprint": fingerprint,
            "raw_object_count": raw_object_count,
            "typed_object_rows": typed_rows
        }),
        edges,
    };
    let report_sha = shared::write_and_verify_report(&fsv_run, &report_path, &fsv);
    println!(
        "issue829 raw_data_lowering_fsv report={} report_sha256={} copy_ledger_sha256={} document_fingerprint={} raw_object_count={}",
        report_path.display(),
        report_sha,
        shared::ledger_sha256(&copy),
        fingerprint,
        raw_object_count,
    );
    Ok(())
}

fn edge_bad_rawcode(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-bad-rawcode-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        COPY_BASE_OBJECT_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue829-bad-rawcode",
            "request_id": "issue829-bad-rawcode",
            "requested_by": "litd-editor-issue829-fsv",
            "initial_document": null,
            "new_object_id": "unit.issue829.bad_rawcode",
            "rawcode": "R8290",
            "base": {
                "base_object_id": "base.unit.footman",
                "kind": "Unit",
                "display_name": "Veteran Footman",
                "properties": {}
            },
            "overrides": {}
        }),
    )
    .expect_err("the lowering valve must reject a rawcode that is not exactly four bytes");
    json!({ "name": "lower_rejects_bad_rawcode", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}

fn edge_reserved_override(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-reserved-override-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        COPY_BASE_OBJECT_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue829-reserved-override",
            "request_id": "issue829-reserved-override",
            "requested_by": "litd-editor-issue829-fsv",
            "initial_document": null,
            "new_object_id": "unit.issue829.reserved_override",
            "rawcode": "R830",
            "base": {
                "base_object_id": "base.unit.footman",
                "kind": "Unit",
                "display_name": "Veteran Footman",
                "properties": {}
            },
            "overrides": { "object.rawcode": "HACK" }
        }),
    )
    .expect_err("the lowering valve must reject a reserved provenance key supplied in overrides");
    json!({ "name": "lower_rejects_reserved_override", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}

fn edge_reserved_removal(root: &std::path::Path, document_path: &std::path::Path) -> Value {
    let ledger = root.join("edge-reserved-removal-ledger.json");
    let before = shared::document_state(document_path);
    let error = call_mcp_object_tool(
        APPLY_OBJECT_DELTA_TOOL,
        json!({
            "document_path": document_path,
            "ledger_path": ledger,
            "ledger_id": "issue829-reserved-removal",
            "request_id": "issue829-reserved-removal",
            "requested_by": "litd-editor-issue829-fsv",
            "initial_document": null,
            "object_id": OBJECT_ID,
            "delta": { "set_kind": null, "upsert_properties": {}, "remove_properties": ["object.base_id"] }
        }),
    )
    .expect_err("the lowering valve must reject removing a reserved provenance key via delta");
    json!({ "name": "lower_rejects_reserved_removal", "before": before, "after": shared::document_state(document_path), "error": error.to_string() })
}
