//! WC3-parity runtime quests + quest log (#839).
//!
//! Quest completion state is gameplay-affecting (victory conditions and triggers read
//! it), so the quest journal lives in the deterministic sim. State transitions are a
//! validated state machine: a completed or failed quest is terminal and cannot be
//! re-opened, and unknown quest/item references error loudly rather than silently
//! no-op. The quest *log* ([`QuestLogView`]) is a one-way presentation projection
//! (required quests first, then optional, stable order).

use std::collections::BTreeMap;

use litd_hash::stable_fingerprint;
use serde::{Deserialize, Serialize};

use crate::EngineError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestState {
    /// Created but not yet active/discovered by the player.
    Undiscovered,
    /// Active and visible in the log.
    Discovered,
    /// Terminal: successfully completed.
    Completed,
    /// Terminal: failed.
    Failed,
}

impl QuestState {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed)
    }
}

/// A single checklist line within a quest (WC3 quest "requirements").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestItem {
    pub text: String,
    pub completed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quest {
    pub id: String,
    pub title: String,
    pub description: String,
    /// Required quests gate victory/defeat; optional quests are side objectives.
    pub required: bool,
    pub state: QuestState,
    pub items: Vec<QuestItem>,
}

/// The quest journal: all quests keyed by id, in deterministic order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestJournal {
    pub quests: BTreeMap<String, Quest>,
}

impl QuestJournal {
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a new quest. Fails if the id is empty or already exists.
    pub fn create(
        &mut self,
        id: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
        required: bool,
        items: Vec<QuestItem>,
    ) -> Result<(), EngineError> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(invalid("quest.id", "must be non-empty"));
        }
        if self.quests.contains_key(&id) {
            return Err(invalid("quest.id", format!("quest '{id}' already exists")));
        }
        self.quests.insert(
            id.clone(),
            Quest {
                id,
                title: title.into(),
                description: description.into(),
                required,
                state: QuestState::Undiscovered,
                items,
            },
        );
        Ok(())
    }

    fn quest_mut(&mut self, id: &str) -> Result<&mut Quest, EngineError> {
        self.quests
            .get_mut(id)
            .ok_or_else(|| invalid("quest.lookup", format!("unknown quest '{id}'")))
    }

    pub fn get(&self, id: &str) -> Option<&Quest> {
        self.quests.get(id)
    }

    /// Discover (activate) a quest. Only valid from `Undiscovered`.
    pub fn discover(&mut self, id: &str) -> Result<(), EngineError> {
        let quest = self.quest_mut(id)?;
        if quest.state != QuestState::Undiscovered {
            return Err(invalid(
                "quest.discover",
                format!("quest '{id}' is already {:?}", quest.state),
            ));
        }
        quest.state = QuestState::Discovered;
        Ok(())
    }

    /// Mark a checklist item complete. Errors on a terminal quest or a bad index.
    pub fn complete_item(&mut self, id: &str, item_index: usize) -> Result<(), EngineError> {
        let quest = self.quest_mut(id)?;
        if quest.state.is_terminal() {
            return Err(invalid(
                "quest.complete_item",
                format!(
                    "quest '{id}' is terminal ({:?}); items are frozen",
                    quest.state
                ),
            ));
        }
        let item = quest.items.get_mut(item_index).ok_or_else(|| {
            invalid(
                "quest.complete_item",
                format!("quest '{id}' has no item at index {item_index}"),
            )
        })?;
        item.completed = true;
        Ok(())
    }

    /// Complete a quest. Only valid from a non-terminal state.
    pub fn complete(&mut self, id: &str) -> Result<(), EngineError> {
        self.terminate(id, QuestState::Completed)
    }

    /// Fail a quest. Only valid from a non-terminal state.
    pub fn fail(&mut self, id: &str) -> Result<(), EngineError> {
        self.terminate(id, QuestState::Failed)
    }

    fn terminate(&mut self, id: &str, target: QuestState) -> Result<(), EngineError> {
        let quest = self.quest_mut(id)?;
        if quest.state.is_terminal() {
            return Err(invalid(
                "quest.terminate",
                format!(
                    "quest '{id}' is already terminal ({:?}); cannot set {target:?}",
                    quest.state
                ),
            ));
        }
        quest.state = target;
        Ok(())
    }

    /// True once every REQUIRED quest is completed (a common victory condition).
    pub fn all_required_completed(&self) -> bool {
        let mut saw_required = false;
        for quest in self.quests.values() {
            if quest.required {
                saw_required = true;
                if quest.state != QuestState::Completed {
                    return false;
                }
            }
        }
        saw_required
    }

    /// Presentation projection: required quests first, then optional, each in id
    /// order; undiscovered quests are hidden (as in WC3).
    pub fn log_view(&self) -> QuestLogView {
        let mut entries: Vec<QuestLogEntry> = self
            .quests
            .values()
            .filter(|quest| quest.state != QuestState::Undiscovered)
            .map(|quest| QuestLogEntry {
                id: quest.id.clone(),
                title: quest.title.clone(),
                required: quest.required,
                state: quest.state,
                completed_items: quest.items.iter().filter(|item| item.completed).count(),
                total_items: quest.items.len(),
            })
            .collect();
        entries.sort_by(|a, b| b.required.cmp(&a.required).then_with(|| a.id.cmp(&b.id)));
        QuestLogView { entries }
    }

    pub fn state_fingerprint(&self) -> Result<String, EngineError> {
        stable_fingerprint(self).map_err(|error| {
            invalid(
                "state_fingerprint",
                format!("failed to fingerprint journal: {error}"),
            )
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestLogEntry {
    pub id: String,
    pub title: String,
    pub required: bool,
    pub state: QuestState,
    pub completed_items: usize,
    pub total_items: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestLogView {
    pub entries: Vec<QuestLogEntry>,
}

fn invalid(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::GamePackageInvalidConfig {
        field: format!("wc3.quests.{}", field.into()),
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "wc3_quests_tests.rs"]
mod wc3_quests_tests;
