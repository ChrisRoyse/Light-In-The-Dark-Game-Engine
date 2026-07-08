use std::collections::BTreeMap;
use std::path::Path;

use calyx_aster::ledger_view::AsterLedgerCfStore;
use calyx_core::{CalyxError, CxId, LedgerRef};
use calyx_ledger::{EntryKind, LedgerCfStore, SubjectId, VerifyResult, decode, verify_chain};
use calyx_sextant::{CALYX_SEXTANT_PROVENANCE_MISSING, sextant_error};

use crate::server::ToolResult;

pub(super) struct VerifiedSearchLedger {
    entries: BTreeMap<u64, calyx_ledger::LedgerEntry>,
}

impl VerifiedSearchLedger {
    pub(super) fn open(path: &Path) -> ToolResult<Self> {
        let store = AsterLedgerCfStore::open(path).map_err(|error| {
            if error.code == "CALYX_LEDGER_CORRUPT" {
                CalyxError::ledger_chain_broken(format!(
                    "search provenance ledger chain unreadable: {}",
                    error.message
                ))
            } else {
                error
            }
        })?;
        let rows = store.scan()?;
        let end = rows
            .iter()
            .map(|row| row.seq)
            .max()
            .map_or(0, |seq| seq.saturating_add(1));
        match verify_chain(&store, 0..end)? {
            VerifyResult::Intact { .. } => {}
            VerifyResult::Broken { at_seq, .. } | VerifyResult::Corrupt { at_seq, .. } => {
                return Err(CalyxError::ledger_chain_broken(format!(
                    "search provenance ledger chain broken at seq={at_seq}"
                ))
                .into());
            }
        }
        let mut entries = BTreeMap::new();
        for row in rows {
            entries.insert(row.seq, decode(&row.bytes)?);
        }
        Ok(Self { entries })
    }

    pub(super) fn require_ref(&self, cx_id: CxId, expected: LedgerRef) -> ToolResult<LedgerRef> {
        let entry = self.entries.get(&expected.seq).ok_or_else(|| {
            missing_provenance(format!(
                "search hit {cx_id} references missing ledger seq {}",
                expected.seq
            ))
        })?;
        if entry.entry_hash != expected.hash {
            return Err(CalyxError::ledger_corrupt(format!(
                "search hit {cx_id} ledger seq {} hash does not match Base provenance",
                expected.seq
            ))
            .into());
        }
        if entry.subject == SubjectId::Cx(cx_id) {
            return Ok(expected);
        }
        if entry.kind == EntryKind::Ingest && ingest_payload_covers_cx(entry, cx_id)? {
            return Ok(expected);
        }
        Err(CalyxError::ledger_corrupt(format!(
            "search hit {cx_id} ledger seq {} subject mismatch",
            expected.seq
        ))
        .into())
    }
}

fn ingest_payload_covers_cx(entry: &calyx_ledger::LedgerEntry, cx_id: CxId) -> ToolResult<bool> {
    let payload: serde_json::Value = serde_json::from_slice(&entry.payload).map_err(|error| {
        CalyxError::ledger_corrupt(format!(
            "search hit {cx_id} ledger seq {} ingest payload is not JSON: {error}",
            entry.seq
        ))
    })?;
    let Some(value) = payload.get("cx_id") else {
        return Err(CalyxError::ledger_corrupt(format!(
            "search hit {cx_id} ledger seq {} ingest payload lacks cx_id",
            entry.seq
        ))
        .into());
    };
    let wanted = cx_id.to_string();
    match value {
        serde_json::Value::String(id) => Ok(id == &wanted),
        serde_json::Value::Array(ids) => {
            for id in ids {
                let Some(id) = id.as_str() else {
                    return Err(CalyxError::ledger_corrupt(format!(
                        "search hit {cx_id} ledger seq {} ingest payload cx_id list has non-string item",
                        entry.seq
                    ))
                    .into());
                };
                if id == wanted {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        _ => Err(CalyxError::ledger_corrupt(format!(
            "search hit {cx_id} ledger seq {} ingest payload cx_id is not string or list",
            entry.seq
        ))
        .into()),
    }
}

fn missing_provenance(message: impl Into<String>) -> CalyxError {
    sextant_error(CALYX_SEXTANT_PROVENANCE_MISSING, message)
}
