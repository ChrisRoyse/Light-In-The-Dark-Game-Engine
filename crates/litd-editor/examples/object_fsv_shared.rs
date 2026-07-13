//! Shared reality-FSV scaffolding for the object/game-data editor proofs (#822-#829).
//!
//! Every editor batch-B example drives the REAL guarded object/game-data MCP tools against a
//! real Calyx Aster vault, then reads the stored document and ledger back to prove
//! `actual == expected`. There are NO mocks: `document_state`, `kind_count`, and
//! `stored_property` all re-read through the Aster store (never `fs::read` of the vault
//! directory, which on Windows aborts with `Os error 5 PermissionDenied`, #1529).
//!
//! Included by each example via `#[path = "object_fsv_shared.rs"] mod shared;`. `litd-editor`
//! sets `autoexamples = false`, so this file is never compiled as an example of its own.
#![allow(dead_code)]

use std::{fs, path::Path};

use litd_editor::mcp_object_tools::{McpObjectToolCallOutput, read_mcp_object_document};
use litd_engine::fsv_artifacts::FsvRun;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

/// Structured snapshot of the stored object document, read back through the Aster store.
/// Reports `false`/zeros when the document has not been created yet so before/after states
/// are directly comparable.
pub fn document_state(document_path: &Path) -> Value {
    if !document_path.exists() {
        return json!({
            "document_exists": false,
            "object_count": 0,
            "kind_counts": {},
        });
    }
    let readback = read_mcp_object_document(document_path).expect("read object document readback");
    json!({
        "document_exists": true,
        "object_count": readback.object_count,
        "kind_counts": readback.kind_counts,
        "bytes": readback.bytes,
        "sha256": readback.sha256,
        "document_fingerprint": readback.document_fingerprint,
    })
}

/// Count of stored objects of one editor kind (e.g. "Buff", "Upgrade", "Destructible"),
/// read back from the Aster store. Zero when the document does not exist yet.
pub fn kind_count(document_path: &Path, kind: &str) -> usize {
    if !document_path.exists() {
        return 0;
    }
    read_mcp_object_document(document_path)
        .expect("read object document readback")
        .kind_counts
        .get(kind)
        .copied()
        .unwrap_or(0)
}

/// Read one stored object's property back from the Aster store, failing loud if the object or
/// property is absent. This is the reality readback that proves a mutation actually landed.
pub fn stored_property(document_path: &Path, object_id: &str, key: &str) -> String {
    let readback = read_mcp_object_document(document_path).expect("read object document readback");
    let object = readback
        .document
        .objects
        .get(object_id)
        .unwrap_or_else(|| panic!("stored object {object_id} is absent from the readback"));
    object
        .properties
        .get(key)
        .cloned()
        .unwrap_or_else(|| panic!("stored object {object_id} is missing property {key}"))
}

/// The store-computed SHA-256 of the ledger a mutating call appended to. Fails loud if the
/// call returned no ledger readback (a mutating tool must always record its ledger).
pub fn ledger_sha256(output: &McpObjectToolCallOutput) -> String {
    output
        .ledger_readback
        .as_ref()
        .expect("mutating object tool call must return a ledger readback")
        .sha256
        .clone()
}

/// The store-computed SHA-256 of the object document a mutating call wrote.
pub fn document_sha256(output: &McpObjectToolCallOutput) -> String {
    output
        .document_readback
        .as_ref()
        .expect("mutating object tool call must return a document readback")
        .sha256
        .clone()
}

/// Serialize the FSV report, read it back through a canonical JSON round-trip, and prove the
/// round-trip is lossless. Returns the `FsvRun`-recorded SHA-256 so the caller can print the
/// reality evidence line.
pub fn write_and_verify_report<T>(fsv_run: &FsvRun, path: &Path, value: &T) -> String
where
    T: Serialize + DeserializeOwned + PartialEq,
{
    let canonical: T =
        serde_json::from_slice(&serde_json::to_vec_pretty(value).expect("serialize FSV report"))
            .expect("canonical FSV report round-trip");
    fs::write(
        path,
        serde_json::to_vec_pretty(&canonical).expect("serialize canonical FSV report"),
    )
    .expect("write FSV report");
    let readback: T = serde_json::from_slice(&fs::read(path).expect("read FSV report"))
        .expect("parse FSV report");
    assert!(
        readback == canonical,
        "FSV report readback mismatch at {}",
        path.display()
    );
    fsv_run
        .record_json_file(path)
        .expect("record FSV report artifact")
        .sha256
}
