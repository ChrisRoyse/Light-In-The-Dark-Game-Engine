//! GPU adapter discovery via wgpu. Fail-loud: if no compatible GPU exists, callers
//! get a structured error rather than a software fallback.

use crate::error::EngineError;

/// A human/log-friendly snapshot of a GPU adapter wgpu reported.
#[derive(Debug, Clone)]
pub struct AdapterReport {
    pub name: String,
    pub backend: String,
    pub device_type: String,
    pub driver: String,
    pub driver_info: String,
}

fn report_of(info: &wgpu::AdapterInfo) -> AdapterReport {
    AdapterReport {
        name: info.name.clone(),
        backend: format!("{:?}", info.backend),
        device_type: format!("{:?}", info.device_type),
        driver: info.driver.clone(),
        driver_info: info.driver_info.clone(),
    }
}

/// Default LitD instance policy: keep internal indirect-call validation, but
/// do not request external API validation layers unless WGPU_* env flags opt in.
pub fn engine_instance_descriptor() -> wgpu::InstanceDescriptor {
    wgpu::InstanceDescriptor {
        flags: engine_instance_flags(),
        ..wgpu::InstanceDescriptor::default()
    }
    .with_env()
}

fn engine_instance_flags() -> wgpu::InstanceFlags {
    wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL
}

fn instance() -> wgpu::Instance {
    wgpu::Instance::new(&engine_instance_descriptor())
}

/// Prefer a discrete GPU; tie-break toward Vulkan (our primary Windows backend,
/// per the engine doctrine) over DX12, then anything else.
fn rank(info: &wgpu::AdapterInfo) -> (u8, u8) {
    let device = match info.device_type {
        wgpu::DeviceType::DiscreteGpu => 3,
        wgpu::DeviceType::IntegratedGpu => 2,
        wgpu::DeviceType::VirtualGpu => 1,
        _ => 0,
    };
    let backend = match info.backend {
        wgpu::Backend::Vulkan => 2,
        wgpu::Backend::Dx12 => 1,
        _ => 0,
    };
    (device, backend)
}

fn enumerate_on(backends: wgpu::Backends) -> Vec<AdapterReport> {
    instance()
        .enumerate_adapters(backends)
        .iter()
        .map(|a| report_of(&a.get_info()))
        .collect()
}

fn primary_on(backends: wgpu::Backends) -> Result<AdapterReport, EngineError> {
    let adapters = instance().enumerate_adapters(backends);
    adapters
        .iter()
        .max_by_key(|a| rank(&a.get_info()))
        .map(|a| report_of(&a.get_info()))
        .ok_or(EngineError::NoAdapter(backends))
}

/// Every adapter wgpu can see on the primary backends (Vulkan / DX12 / Metal).
pub fn enumerate_adapters() -> Vec<AdapterReport> {
    enumerate_on(wgpu::Backends::PRIMARY)
}

/// Pick the best adapter (discrete GPU, Vulkan-preferred), or fail loud if none exist.
pub fn primary_adapter() -> Result<AdapterReport, EngineError> {
    primary_on(wgpu::Backends::PRIMARY)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// HAPPY PATH: this workstation has a real GPU, so PRIMARY must yield one,
    /// and the chosen primary must be a discrete GPU.
    #[test]
    fn primary_backends_find_a_discrete_gpu() {
        let all = enumerate_on(wgpu::Backends::PRIMARY);
        assert!(
            !all.is_empty(),
            "expected at least one GPU adapter on PRIMARY backends"
        );
        let primary = primary_adapter().expect("a real GPU must be selectable on this machine");
        assert_eq!(
            primary.device_type, "DiscreteGpu",
            "primary should be the discrete GPU, got {primary:?}"
        );
    }

    /// EDGE / FAIL-LOUD: with no backends enabled there are zero adapters, and we
    /// must return the structured NoAdapter error — never a silent fallback.
    #[test]
    fn empty_backends_fail_loud_with_no_adapter() {
        assert!(enumerate_on(wgpu::Backends::empty()).is_empty());
        match primary_on(wgpu::Backends::empty()) {
            Err(EngineError::NoAdapter(b)) => assert_eq!(b, wgpu::Backends::empty()),
            other => panic!("expected NoAdapter error, got {other:?}"),
        }
    }

    #[test]
    fn litd_instance_flags_do_not_request_external_validation_by_default() {
        let flags = engine_instance_flags();
        assert!(!flags.contains(wgpu::InstanceFlags::VALIDATION));
        assert!(flags.contains(wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL));
    }
}
