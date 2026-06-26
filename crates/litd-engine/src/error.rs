//! Fail-loud engine error taxonomy. No fallbacks, no silent failures: every error
//! says exactly what failed and (where useful) how to fix it.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error(
        "no compatible GPU adapter found on backends {0:?} — a Vulkan or DX12 capable GPU is \
         required; there is NO software fallback by design"
    )]
    NoAdapter(wgpu::Backends),
}
