//! Real-device validation of the concealment WGSL module. All states share one
//! WGSL source, so a single `create_shader_module` under a validation error
//! scope proves every fragment entry compiles on a live wgpu device. Pixel-level
//! gallery capture remains a main-session GPU FSV (this only proves compilation).

use serde::{Deserialize, Serialize};

use crate::{EngineError, gpu::GpuContext};

use super::CONCEALMENT_EFFECTS_WGSL;

/// Evidence that the concealment WGSL compiled on a real device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConcealmentShaderGpuReadback {
    pub wgsl_source_bytes: usize,
    pub wgsl_source_hash: String,
    pub compiled: bool,
}

/// Create the concealment shader module on the device and surface any WGSL
/// validation error loudly.
pub async fn validate_concealment_shaders_gpu(
    context: &GpuContext,
) -> Result<ConcealmentShaderGpuReadback, EngineError> {
    let device = context.device();
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let _module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("litd-concealment-effects"),
        source: wgpu::ShaderSource::Wgsl(CONCEALMENT_EFFECTS_WGSL.into()),
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|error| gpu_error("wgpu_poll", error.to_string()))?;
    if let Some(error) = device.pop_error_scope().await {
        return Err(gpu_error("wgpu_validation", error.to_string()));
    }
    Ok(ConcealmentShaderGpuReadback {
        wgsl_source_bytes: CONCEALMENT_EFFECTS_WGSL.len(),
        wgsl_source_hash: litd_hash::fnv1a64_hex(CONCEALMENT_EFFECTS_WGSL.as_bytes()),
        compiled: true,
    })
}

fn gpu_error(field: &str, reason: String) -> EngineError {
    EngineError::ConcealmentVfxInvalidConfig {
        state: "gpu".to_string(),
        field: field.to_string(),
        reason,
    }
}
