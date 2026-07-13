use std::path::Path;

use litd_engine::calyx_json_store::{CalyxJsonWalReadback, read_calyx_json_wal_write};
use serde_json::{Value, json};

use super::FsvResult;

pub(super) fn physical_wal_proof(
    vault: &Path,
    rename: &Value,
    final_read: &Value,
    expected_entries: usize,
) -> FsvResult<Value> {
    let generation_seq = rename
        .pointer("/action/stage/seq")
        .and_then(Value::as_u64)
        .ok_or("rename stage lacks physical generation sequence")?;
    let manifest_seq = final_read
        .get("manifest_seq")
        .and_then(Value::as_u64)
        .ok_or("final read lacks physical manifest sequence")?;
    let generation = read_calyx_json_wal_write(vault, generation_seq)?;
    let manifest = read_calyx_json_wal_write(vault, manifest_seq)?;
    require_wal_hash(&generation.sha256, final_read, "content_row_sha256")?;
    require_wal_hash(&manifest.sha256, final_read, "manifest_row_sha256")?;
    let generation_json: Value = serde_json::from_slice(&generation.bytes)?;
    let manifest_json: Value = serde_json::from_slice(&manifest.bytes)?;
    if generation_json
        .pointer("/payload/payload/generation")
        .and_then(Value::as_u64)
        != Some(2)
        || generation_json
            .pointer("/payload/payload/ledger/entries")
            .and_then(Value::as_array)
            .map(Vec::len)
            != Some(expected_entries)
        || manifest_json
            .pointer("/payload/generation")
            .and_then(Value::as_u64)
            != Some(2)
        || manifest_json.pointer("/payload/generation_id") != final_read.get("generation_id")
    {
        return Err("decoded physical WAL payload does not match final generation 2".into());
    }
    Ok(json!({
        "generation": wal_summary(&generation),
        "manifest": wal_summary(&manifest),
        "decoded_generation": 2,
        "decoded_entry_count": expected_entries,
        "hashes_match_reopened_rows": true
    }))
}

fn require_wal_hash(actual: &str, logical: &Value, field: &str) -> FsvResult<()> {
    let expected = logical
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("final logical read lacks {field}"))?;
    if actual != expected {
        return Err(
            format!("physical WAL {field} mismatch: expected {expected}, actual {actual}").into(),
        );
    }
    Ok(())
}

fn wal_summary(wal: &CalyxJsonWalReadback) -> Value {
    json!({
        "seq": wal.seq,
        "bytes": wal.byte_len,
        "sha256": wal.sha256,
        "frame_sha256": wal.frame_sha256,
        "segment_path": wal.segment_path,
        "segment_sha256": wal.segment_sha256,
        "start_offset": wal.start_offset,
        "end_offset": wal.end_offset,
        "wal_rows": wal.wal_row_count,
        "graph_rows": wal.graph_row_count,
        "time_index_rows": wal.time_index_row_count
    })
}
