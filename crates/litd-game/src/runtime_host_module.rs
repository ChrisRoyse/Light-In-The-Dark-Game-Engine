use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use litd_engine::{
    EngineError,
    app::{AppModule, FrameTick},
    game_package::RuntimePackageReadback,
    game_runtime::{CampaignFlow, MatchRuntimeSession, SessionOrder},
};

use crate::runtime_state::RuntimeCounterState;

/// #1852: the save slot a campaign package's flow runner boots into by default.
const CAMPAIGN_DEFAULT_SAVE_SLOT: u32 = 1;

#[derive(Default)]
pub(super) struct RuntimeCounters {
    starts: AtomicU64,
    fixed_ticks: AtomicU64,
    updates: AtomicU64,
    shutdowns: AtomicU64,
    // #1843: composed match-runtime session evidence, surfaced into the runtime state.
    session_active: AtomicBool,
    session_ticks: AtomicU64,
    session_state_hash: AtomicU64,
}

impl RuntimeCounters {
    pub(super) fn snapshot(&self) -> RuntimeCounterState {
        let session_active = self.session_active.load(Ordering::Relaxed);
        RuntimeCounterState {
            runtime_start_calls: self.starts.load(Ordering::Relaxed),
            fixed_tick_total: self.fixed_ticks.load(Ordering::Relaxed),
            update_total: self.updates.load(Ordering::Relaxed),
            runtime_shutdown_calls: self.shutdowns.load(Ordering::Relaxed),
            session_active,
            session_ticks: self.session_ticks.load(Ordering::Relaxed),
            session_state_hash: if session_active {
                format!("{:016x}", self.session_state_hash.load(Ordering::Relaxed))
            } else {
                String::new()
            },
        }
    }
}

/// The sim-side runtime module. When the loaded package carries lowered runtime datasets
/// (#1843), it instantiates the composed [`MatchRuntimeSession`] from that PACKAGE data
/// and advances it one deterministic tick per fixed update, so `litd-game` actually runs
/// the Wave-4 systems (economy/match/fog/day-night/HUD) rather than an empty counter.
pub(super) struct GameRuntimeModule {
    counters: Arc<RuntimeCounters>,
    session: Option<MatchRuntimeSession>,
}

impl GameRuntimeModule {
    /// Build the module and, if the package carries runtime datasets, instantiate the
    /// composed session from them. A corrupt dataset already failed the package load, so
    /// reaching here with a present-but-invalid manifest is impossible; a build failure
    /// (e.g. degenerate fog grid) is surfaced loud.
    pub(super) fn from_package(
        counters: Arc<RuntimeCounters>,
        package: &RuntimePackageReadback,
    ) -> Result<Self, EngineError> {
        let session = Self::boot_session(package)?;
        if let Some(session) = &session {
            counters.session_active.store(true, Ordering::Relaxed);
            counters
                .session_state_hash
                .store(session.combined_state_hash(), Ordering::Relaxed);
        }
        Ok(Self { counters, session })
    }

    /// Resolve which match session (if any) this package boots into:
    /// - a #1843 single-map runtime package boots its embedded datasets directly;
    /// - a #1852 campaign package boots its ENTRY chapter's match via the campaign flow
    ///   runner (a cinematic entry chapter that embeds no datasets boots no session);
    /// - a plain package (no runtime, no campaign) boots no session (tick counter only).
    fn boot_session(
        package: &RuntimePackageReadback,
    ) -> Result<Option<MatchRuntimeSession>, EngineError> {
        if let Some(manifest) = &package.runtime {
            let session = MatchRuntimeSession::from_manifest(manifest)
                .map_err(|error| runtime_host_error("session.build", error.to_string()))?;
            return Ok(Some(session));
        }
        if let Some(campaign) = &package.campaign {
            let flow = CampaignFlow::boot(campaign.clone(), CAMPAIGN_DEFAULT_SAVE_SLOT)
                .map_err(|error| runtime_host_error("campaign.boot", error.to_string()))?;
            if flow.current_chapter_boots_match() {
                let session = flow
                    .instantiate_current_session()
                    .map_err(|error| runtime_host_error("campaign.session", error.to_string()))?;
                return Ok(Some(session));
            }
        }
        Ok(None)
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
        if let Some(session) = &mut self.session {
            // Advance the composed runtime one deterministic tick from package data.
            let report = session
                .apply(SessionOrder::Tick)
                .map_err(|error| runtime_host_error("session.tick", error.to_string()))?;
            self.counters
                .session_ticks
                .store(report.applied_tick, Ordering::Relaxed);
            self.counters
                .session_state_hash
                .store(report.combined_state_hash, Ordering::Relaxed);
        }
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
