//! WC3-parity runtime leaderboards + multiboards (#840).
//!
//! Leaderboards and multiboards are scoreboards: they PRESENT sim-derived integer
//! values (kills, gold, score) and never feed back into the deterministic tick, so they
//! sit on the presentation side of the #1071 split. Values are integers for stable
//! ordering; the ranked projection is deterministic (descending by value, ties broken by
//! label) so two machines render identical boards. Grid shape is validated loudly:
//! a row whose width mismatches the column count is rejected, never truncated.

use litd_hash::stable_fingerprint;
use serde::{Deserialize, Serialize};

use crate::EngineError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaderboardRow {
    pub label: String,
    pub value: i64,
}

/// An ordered scoreboard bound to a title. Rows are stored in insertion order;
/// [`Leaderboard::ranked`] produces the sorted display view.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leaderboard {
    pub title: String,
    pub rows: Vec<LeaderboardRow>,
}

impl Leaderboard {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            rows: Vec::new(),
        }
    }

    /// Set (or insert) a labelled value. Labels are unique keys.
    pub fn set_value(&mut self, label: impl Into<String>, value: i64) -> Result<(), EngineError> {
        let label = label.into();
        if label.trim().is_empty() {
            return Err(invalid("leaderboard.label", "must be non-empty"));
        }
        if let Some(row) = self.rows.iter_mut().find(|row| row.label == label) {
            row.value = value;
        } else {
            self.rows.push(LeaderboardRow { label, value });
        }
        Ok(())
    }

    /// Deterministic ranked projection: descending by value, ties broken by
    /// ascending label so the order is total and reproducible.
    pub fn ranked(&self) -> Vec<RankedRow> {
        let mut rows = self.rows.clone();
        rows.sort_by(|a, b| b.value.cmp(&a.value).then_with(|| a.label.cmp(&b.label)));
        rows.into_iter()
            .enumerate()
            .map(|(index, row)| RankedRow {
                rank: index as u32 + 1,
                label: row.label,
                value: row.value,
            })
            .collect()
    }

    pub fn state_fingerprint(&self) -> Result<String, EngineError> {
        stable_fingerprint(self).map_err(|error| {
            invalid(
                "state_fingerprint",
                format!("failed to fingerprint leaderboard: {error}"),
            )
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RankedRow {
    pub rank: u32,
    pub label: String,
    pub value: i64,
}

/// One grid cell. `value` is optional so a cell can show pure text (a header) or a
/// number (a stat).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiboardCell {
    pub text: String,
    pub value: Option<i64>,
}

impl MultiboardCell {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            value: None,
        }
    }

    pub fn stat(text: impl Into<String>, value: i64) -> Self {
        Self {
            text: text.into(),
            value: Some(value),
        }
    }
}

/// A fixed-width grid scoreboard (WC3 multiboard). Every row must have exactly
/// `columns` cells.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Multiboard {
    pub title: String,
    pub columns: usize,
    pub rows: Vec<Vec<MultiboardCell>>,
}

impl Multiboard {
    pub fn new(title: impl Into<String>, columns: usize) -> Result<Self, EngineError> {
        if columns == 0 {
            return Err(invalid("multiboard.columns", "must be > 0"));
        }
        Ok(Self {
            title: title.into(),
            columns,
            rows: Vec::new(),
        })
    }

    /// Append a row. Rejected (not truncated/padded) if its width is not exactly
    /// `columns`.
    pub fn push_row(&mut self, cells: Vec<MultiboardCell>) -> Result<(), EngineError> {
        if cells.len() != self.columns {
            return Err(invalid(
                "multiboard.push_row",
                format!(
                    "row has {} cells but the board has {} columns",
                    cells.len(),
                    self.columns
                ),
            ));
        }
        self.rows.push(cells);
        Ok(())
    }

    /// Overwrite a single cell with bounds checking.
    pub fn set_cell(
        &mut self,
        row: usize,
        col: usize,
        cell: MultiboardCell,
    ) -> Result<(), EngineError> {
        if col >= self.columns {
            return Err(invalid(
                "multiboard.set_cell",
                format!("column {col} out of range (0..{})", self.columns),
            ));
        }
        let row_count = self.rows.len();
        let target = self.rows.get_mut(row).ok_or_else(|| {
            invalid(
                "multiboard.set_cell",
                format!("row {row} out of range (0..{row_count})"),
            )
        })?;
        target[col] = cell;
        Ok(())
    }

    pub fn get(&self, row: usize, col: usize) -> Option<&MultiboardCell> {
        self.rows.get(row).and_then(|cells| cells.get(col))
    }

    pub fn state_fingerprint(&self) -> Result<String, EngineError> {
        stable_fingerprint(self).map_err(|error| {
            invalid(
                "state_fingerprint",
                format!("failed to fingerprint multiboard: {error}"),
            )
        })
    }
}

fn invalid(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::GamePackageInvalidConfig {
        field: format!("wc3.leaderboards.{}", field.into()),
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "wc3_leaderboards_tests.rs"]
mod wc3_leaderboards_tests;
