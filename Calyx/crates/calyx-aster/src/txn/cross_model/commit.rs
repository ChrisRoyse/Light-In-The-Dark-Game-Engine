use std::time::Duration;

use calyx_core::{Clock, Result, Seq};
use calyx_ledger::{ActorId, EntryKind, SubjectId};

use crate::vault::AsterVault;

use super::super::CALYX_TXN_COST_CAP;
use super::CrossModelTxn;

impl<'h> CrossModelTxn<'h> {
    pub fn commit_with_ledger_entry<C: Clock>(
        mut self,
        vault: &AsterVault<C>,
        kind: EntryKind,
        subject: SubjectId,
        payload: Vec<u8>,
        actor: ActorId,
    ) -> Result<Seq> {
        self.handle.verify_vault(vault)?;
        self.ensure_snapshot(vault);
        if self.cost_cap_ms.is_none() && !self.batch.is_empty() {
            return self.fail(CALYX_TXN_COST_CAP, "cross-model writes require cost_cap_ms");
        }
        if let Some(cap) = self.cost_cap_ms {
            let cap = Duration::from_millis(cap as u64);
            if self.started_at.elapsed() > cap {
                return self.fail(CALYX_TXN_COST_CAP, "transaction exceeded its cost cap");
            }
        }
        if self.batch.is_empty() {
            self.stage_empty_marker(vault);
        }
        let rows = self
            .batch
            .iter()
            .map(|row| (row.cf, row.key.clone(), row.value.clone()));
        let result = vault.write_cf_batch_with_ledger_entry(rows, kind, subject, payload, actor);
        self.finish();
        result
    }
}
