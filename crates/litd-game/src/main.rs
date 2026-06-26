//! `litd-game` — the game runner. Runs a packaged `.litdgame` on the engine runtime.
//! Stub for now: proves the runner crate builds on the engine (dependency direction).

fn main() {
    litd_engine::init_logging();
    tracing::info!(
        version = litd_engine::VERSION,
        "Light in the Dark — game runner (stub)"
    );
}
