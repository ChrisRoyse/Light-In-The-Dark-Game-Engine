//! #1855: session dispatch helpers for the runtime-EFFECT orders that reach the
//! WC3-parity HUD/victory subsystems (quests #839, timers #841, dialogs #842,
//! floating text #843, victory/defeat #838).
//!
//! Most effect orders are one-liners handled inline in [`super::MatchRuntimeSession::
//! dispatch`]; the ones needing a small amount of typed construction (floating text)
//! live here so `session_orders.rs` stays under the 500-line ratchet. Every effect
//! mutates a subsystem already folded into `combined_state_hash` (the HUD world or
//! the match state), so no new hash field is required and replay is deterministic.

use super::super::hud::HudColor;
use super::super::hud::floating_text::FloatingTextSpawn;
use super::GameRuntimeError;
use super::{MatchRuntimeSession, SessionOrder};

impl MatchRuntimeSession {
    /// Spawn a floating-text tag (WC3 `CreateTextTag`) at the current HUD tick.
    /// Fails loud on a zero lifespan / fade-past-lifespan / empty text (the negative
    /// control the floating-text subsystem enforces).
    pub(super) fn spawn_floating_text(
        &mut self,
        order: &SessionOrder,
    ) -> Result<(), GameRuntimeError> {
        let SessionOrder::SpawnFloatingText {
            text,
            position_mm,
            velocity_mm_per_tick,
            color,
            lifespan_ticks,
            fade_start_ticks,
        } = order
        else {
            return Err(GameRuntimeError::Invalid {
                field: "session.spawn_floating_text".to_string(),
                reason: "dispatched a non-SpawnFloatingText order".to_string(),
            });
        };
        let now = self.hud.tick();
        self.hud.floating.spawn(
            FloatingTextSpawn {
                text: text.clone(),
                position_mm: *position_mm,
                velocity_mm_per_tick: *velocity_mm_per_tick,
                color: HudColor::new(color[0], color[1], color[2], color[3]),
                lifespan_ticks: *lifespan_ticks,
                fade_start_ticks: *fade_start_ticks,
            },
            now,
        )?;
        Ok(())
    }
}
