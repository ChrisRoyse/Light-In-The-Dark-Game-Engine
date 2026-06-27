//! `litd-engine` — the Light in the Dark engine core (built on Calyx).
//!
//! This is the reusable engine library: rendering, sim, assets, etc. The editor and
//! the game runner are thin binaries on top of it (dependency direction never reverses).

pub mod app;
pub mod diagnostics;
pub mod ecs;
pub mod error;
pub mod gpu;
pub mod input;
pub mod math;
pub mod presentation;
pub mod reflection;
pub mod render;
pub mod scene;
pub mod sim;
pub mod sim_order;
pub mod sim_replay;

#[cfg(test)]
mod sim_order_tests;
#[cfg(test)]
mod sim_replay_tests;
#[cfg(test)]
mod sim_tests;

pub use error::EngineError;

#[cfg(test)]
mod presentation_tests;

/// Engine version, sourced from this crate's Cargo manifest.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Initialize structured, fail-loud logging. Safe to call once at startup.
pub fn init_logging() {
    use tracing_subscriber::{EnvFilter, fmt};
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new("info,litd_engine=debug,litd_editor=debug,litd_game=debug")
    });
    let _ = fmt().with_env_filter(filter).with_target(true).try_init();
}
