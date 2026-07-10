use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use litd_engine::{
    EngineError,
    app::{AppModule, FrameTick},
};

use crate::runtime_state::RuntimeCounterState;

#[derive(Default)]
pub(super) struct RuntimeCounters {
    starts: AtomicU64,
    fixed_ticks: AtomicU64,
    updates: AtomicU64,
    shutdowns: AtomicU64,
}

impl RuntimeCounters {
    pub(super) fn snapshot(&self) -> RuntimeCounterState {
        RuntimeCounterState {
            runtime_start_calls: self.starts.load(Ordering::Relaxed),
            fixed_tick_total: self.fixed_ticks.load(Ordering::Relaxed),
            update_total: self.updates.load(Ordering::Relaxed),
            runtime_shutdown_calls: self.shutdowns.load(Ordering::Relaxed),
        }
    }
}

pub(super) struct GameRuntimeModule {
    counters: Arc<RuntimeCounters>,
}

impl GameRuntimeModule {
    pub(super) fn new(counters: Arc<RuntimeCounters>) -> Self {
        Self { counters }
    }
}

impl AppModule for GameRuntimeModule {
    fn name(&self) -> &'static str {
        "game.runtime"
    }

    fn on_start(&mut self) -> Result<(), EngineError> {
        self.counters.starts.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn on_fixed_update(&mut self, _tick: &FrameTick) -> Result<(), EngineError> {
        self.counters.fixed_ticks.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn on_update(&mut self, _tick: &FrameTick) -> Result<(), EngineError> {
        self.counters.updates.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn on_shutdown(&mut self) -> Result<(), EngineError> {
        self.counters.shutdowns.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

pub(super) fn runtime_host_error(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> EngineError {
    let field = format!("litd_game.runtime.{}", field.into());
    let reason = reason.into();
    tracing::error!(
        field = %field,
        reason = %reason,
        code = "LITD-GAME-RUNTIME-HOST",
        "litd-game runtime host failed"
    );
    EngineError::GamePackageInvalidConfig { field, reason }
}
