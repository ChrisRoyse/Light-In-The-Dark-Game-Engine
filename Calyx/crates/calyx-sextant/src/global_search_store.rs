use calyx_aster::cf::ColumnFamily;
use calyx_aster::plain_column::PlainColumn;
use calyx_aster::vault::AsterVault;
use calyx_core::{Clock, Result, Seq};
use serde::Serialize;

use crate::error::{CALYX_SEXTANT_GLOBAL_SEARCH_LEDGER_MISMATCH, sextant_error};

pub(crate) const GLOBAL_SEARCH_COLLECTION: &str = "calyx_sextant_global_search";
pub(crate) const CORPUS_LEDGER_COLUMN: &[u8] = b"corpus_ledger_json";
pub(crate) const QUERY_LEDGER_COLUMN: &[u8] = b"query_ledger_json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GlobalSearchLedgerReadback {
    pub seq: Seq,
    pub graph_rows: usize,
    pub cell_key_hex: String,
    pub index_key_hex: String,
    pub blake3: String,
    pub bytes_len: usize,
}

pub(crate) fn write_json_ledger<C, T>(
    vault: &AsterVault<C>,
    row: &[u8],
    column: &[u8],
    value: &T,
) -> Result<GlobalSearchLedgerReadback>
where
    C: Clock,
    T: Serialize,
{
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| {
        sextant_error(
            CALYX_SEXTANT_GLOBAL_SEARCH_LEDGER_MISMATCH,
            format!("serialize global-search ledger: {error}"),
        )
    })?;
    let column_store = PlainColumn::new(vault, GLOBAL_SEARCH_COLLECTION)?;
    let commit = column_store.put(row, column, &bytes)?;
    let readback = column_store
        .get(commit.seq, row, column)?
        .ok_or_else(|| ledger_error("ledger missing immediately after put"))?;
    if readback != bytes {
        return Err(ledger_error(
            "ledger bytes differed immediately after Graph CF put",
        ));
    }
    let rows = vault.scan_cf_at(commit.seq, ColumnFamily::Graph)?;
    let cell_ok = rows
        .iter()
        .any(|(key, value)| key == &commit.cell_key && value.as_slice() == bytes);
    let index_ok = rows
        .iter()
        .any(|(key, value)| key == &commit.index_key && value.as_slice() == bytes);
    if !cell_ok || !index_ok {
        return Err(ledger_error(
            "Graph CF did not contain both row-major and column-major ledger rows",
        ));
    }
    Ok(GlobalSearchLedgerReadback {
        seq: commit.seq,
        graph_rows: rows.len(),
        cell_key_hex: hex_preview(&commit.cell_key),
        index_key_hex: hex_preview(&commit.index_key),
        blake3: blake3::hash(&bytes).to_hex().to_string(),
        bytes_len: bytes.len(),
    })
}

pub(crate) fn corpus_row(corpus_id: &str) -> Vec<u8> {
    format!("global_search/corpus/{corpus_id}").into_bytes()
}

pub(crate) fn query_row(corpus_id: &str, query_id: &str) -> Vec<u8> {
    format!("global_search/query/{corpus_id}/{query_id}").into_bytes()
}

fn ledger_error(message: impl Into<String>) -> calyx_core::CalyxError {
    sextant_error(CALYX_SEXTANT_GLOBAL_SEARCH_LEDGER_MISMATCH, message)
}

fn hex_preview(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take(24)
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join("")
}
