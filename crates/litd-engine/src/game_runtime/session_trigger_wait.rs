//! Deterministic continuation handling for trigger `Wait` actions.

use super::super::trigger_graph::{LoweredTriggerGraph, TriggerAction};
use super::{
    GameRuntimeError, MatchRuntimeSession, PendingTriggerActions, SessionOrder, TriggerRuntime,
};

impl TriggerRuntime {
    /// Number of suspended trigger action lists awaiting a deterministic due tick.
    pub fn pending_action_count(&self) -> usize {
        self.pending_actions.len()
    }
}

impl MatchRuntimeSession {
    pub(super) fn resume_due_trigger_actions(
        &self,
        state: &mut TriggerRuntime,
        graph: &LoweredTriggerGraph,
        tick: u64,
        plan: &mut Vec<SessionOrder>,
    ) -> Result<(), GameRuntimeError> {
        let pending = std::mem::take(&mut state.pending_actions);
        for continuation in pending {
            if continuation.due_tick > tick {
                state.pending_actions.push(continuation);
                continue;
            }
            self.plan_trigger_action_sequence(
                state,
                graph,
                continuation.trigger_index,
                continuation.action_index,
                tick,
                plan,
            )?;
        }
        Ok(())
    }

    pub(super) fn plan_trigger_action_sequence(
        &self,
        state: &mut TriggerRuntime,
        graph: &LoweredTriggerGraph,
        trigger_index: usize,
        action_index: usize,
        tick: u64,
        plan: &mut Vec<SessionOrder>,
    ) -> Result<(), GameRuntimeError> {
        let trigger =
            graph
                .triggers
                .get(trigger_index)
                .ok_or_else(|| GameRuntimeError::Invalid {
                    field: "session.trigger.wait.trigger_index".to_string(),
                    reason: format!("missing lowered trigger index {trigger_index}"),
                })?;
        for (index, action) in trigger.actions.iter().enumerate().skip(action_index) {
            if let TriggerAction::Wait { duration_ticks } = action {
                let due_tick =
                    tick.checked_add(*duration_ticks)
                        .ok_or_else(|| GameRuntimeError::Invalid {
                            field: "session.trigger.wait.due_tick".to_string(),
                            reason: format!(
                                "tick {tick} plus wait duration {duration_ticks} overflows u64"
                            ),
                        })?;
                if index + 1 < trigger.actions.len() {
                    state.pending_actions.push(PendingTriggerActions {
                        due_tick,
                        trigger_index,
                        action_index: index + 1,
                    });
                }
                return Ok(());
            }
            self.plan_trigger_action(state, action, plan)?;
        }
        Ok(())
    }
}
