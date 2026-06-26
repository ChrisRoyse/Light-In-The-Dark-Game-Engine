//! `litd-editor` — the Light in the Dark editor entry point.
//!
//! First foundation milestone: prove the engine links wgpu and sees the real GPU.
//! (The world-view window + render come next, per #1225 / renderer epic #1085.)

use std::process::ExitCode;

fn main() -> ExitCode {
    litd_engine::init_logging();
    tracing::info!(version = litd_engine::VERSION, "Light in the Dark — editor starting");

    let adapters = litd_engine::gpu::enumerate_adapters();
    if adapters.is_empty() {
        tracing::error!("no GPU adapters found — cannot run the editor (no software fallback by design)");
        return ExitCode::FAILURE;
    }
    for (i, a) in adapters.iter().enumerate() {
        tracing::info!(
            index = i,
            name = %a.name,
            backend = %a.backend,
            device_type = %a.device_type,
            driver = %a.driver_info,
            "GPU adapter discovered"
        );
    }

    match litd_engine::gpu::primary_adapter() {
        Ok(a) => {
            tracing::info!(name = %a.name, backend = %a.backend, "primary GPU selected");
            ExitCode::SUCCESS
        }
        Err(e) => {
            tracing::error!(error = %e, "failed to select a GPU");
            ExitCode::FAILURE
        }
    }
}
