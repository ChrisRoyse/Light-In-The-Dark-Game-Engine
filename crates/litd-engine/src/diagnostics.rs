//! Structured fail-loud diagnostics for engine errors.

use std::error::Error;

use crate::EngineError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorReport {
    pub code: &'static str,
    pub message: String,
    pub remediation: &'static str,
    pub source_error: Option<String>,
}

impl ErrorReport {
    pub fn as_key_values(&self) -> String {
        format!(
            "error_code={}\nerror_message={}\nremediation={}\nsource_error={}\n",
            self.code,
            self.message,
            self.remediation,
            self.source_error.as_deref().unwrap_or("")
        )
    }
}

impl EngineError {
    pub fn report(&self) -> ErrorReport {
        ErrorReport {
            code: self.code(),
            message: self.to_string(),
            remediation: self.remediation(),
            source_error: self.source().map(ToString::to_string),
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::NoAdapter(_) => "LITD-GPU-NO-ADAPTER",
            Self::SurfaceCreate(_) => "LITD-RENDER-SURFACE-CREATE",
            Self::NoSurfaceAdapter => "LITD-RENDER-NO-SURFACE-ADAPTER",
            Self::RequestAdapter(_) => "LITD-RENDER-REQUEST-ADAPTER",
            Self::RequestDevice(_) => "LITD-RENDER-REQUEST-DEVICE",
            Self::NoSurfaceConfig { .. } => "LITD-RENDER-NO-SURFACE-CONFIG",
            Self::InvalidSurfaceSize { .. } => "LITD-RENDER-INVALID-SURFACE-SIZE",
            Self::SurfaceFrame(_) => "LITD-RENDER-SURFACE-FRAME",
            Self::DuplicateModule(_) => "LITD-APP-DUPLICATE-MODULE",
            Self::ModuleRegistrationClosed(_) => "LITD-APP-REGISTRATION-CLOSED",
            Self::AppRuntimeNotStarted => "LITD-APP-FRAME-BEFORE-START",
            Self::UnknownFailLoudProbe(_) => "LITD-FOUNDATION-UNKNOWN-FAIL-LOUD-PROBE",
            Self::LoggingInvalidConfig { .. } => "LITD-FOUNDATION-LOGGING-INVALID-CONFIG",
            Self::InvalidAabb { .. } => "LITD-MATH-INVALID-AABB",
            Self::FixedPointDivideByZero => "LITD-MATH-FIXED-DIVIDE-BY-ZERO",
            Self::FixedPointOverflow { .. } => "LITD-MATH-FIXED-OVERFLOW",
            Self::SimInvalidConfig { .. } => "LITD-SIM-INVALID-CONFIG",
            Self::SimCapacityExceeded { .. } => "LITD-SIM-CAPACITY-EXCEEDED",
            Self::SimOrderCapacityExceeded { .. } => "LITD-SIM-ORDER-CAPACITY-EXCEEDED",
            Self::SimBodyMissing { .. } => "LITD-SIM-BODY-MISSING",
            Self::SimTickOverflow => "LITD-SIM-TICK-OVERFLOW",
            Self::EcsEntityNotAlive { .. } => "LITD-ECS-ENTITY-NOT-ALIVE",
            Self::EcsMissingComponent { .. } => "LITD-ECS-MISSING-COMPONENT",
            Self::EcsDuplicateComponent { .. } => "LITD-ECS-DUPLICATE-COMPONENT",
            Self::EcsQueryDuplicateComponent { .. } => "LITD-ECS-DUPLICATE-QUERY-COMPONENT",
            Self::EcsComponentStorageMismatch { .. } => "LITD-ECS-STORAGE-MISMATCH",
            Self::SceneDuplicateNode { .. } => "LITD-SCENE-DUPLICATE-NODE",
            Self::SceneNodeMissing { .. } => "LITD-SCENE-NODE-MISSING",
            Self::SceneParentCycle { .. } => "LITD-SCENE-PARENT-CYCLE",
            Self::ReflectionDuplicateType { .. } => "LITD-REFLECT-DUPLICATE-TYPE",
            Self::SerializationFailed { .. } => "LITD-REFLECT-SERIALIZATION-FAILED",
            Self::SerializedTypeMismatch { .. } => "LITD-REFLECT-TYPE-MISMATCH",
            Self::SerializedFingerprintMismatch { .. } => "LITD-REFLECT-FINGERPRINT-MISMATCH",
            Self::PbrMaterialInvalidFactor { .. } => "LITD-RENDER-PBR-INVALID-FACTOR",
            Self::PbrInvalidVector { .. } => "LITD-RENDER-PBR-INVALID-VECTOR",
            Self::ClusteredLightingInvalidConfig { .. } => {
                "LITD-RENDER-CLUSTERED-LIGHTING-INVALID-CONFIG"
            }
            Self::ClusteredLightingClusterOverflow { .. } => {
                "LITD-RENDER-CLUSTERED-LIGHTING-OVERFLOW"
            }
            Self::ShadowInvalidConfig { .. } => "LITD-RENDER-SHADOW-INVALID-CONFIG",
            Self::ShadowAtlasOverflow { .. } => "LITD-RENDER-SHADOW-ATLAS-OVERFLOW",
            Self::PostProcessInvalidConfig { .. } => "LITD-RENDER-POST-INVALID-CONFIG",
            Self::ScreenSpaceInvalidConfig { .. } => "LITD-RENDER-SCREEN-SPACE-INVALID-CONFIG",
            Self::BatchingInvalidConfig { .. } => "LITD-RENDER-BATCHING-INVALID-CONFIG",
            Self::BatchingDrawLimitExceeded { .. } => "LITD-RENDER-BATCHING-DRAW-LIMIT",
            Self::ShaderInvalidConfig { .. } => "LITD-RENDER-SHADER-INVALID-CONFIG",
            Self::ShaderBindingValidationFailed { .. } => "LITD-RENDER-SHADER-BINDING-VALIDATION",
            Self::StylizedShaderInvalidConfig { .. } => {
                "LITD-RENDER-STYLIZED-SHADER-INVALID-CONFIG"
            }
            Self::CameraInvalidConfig { .. } => "LITD-RENDER-CAMERA-INVALID-CONFIG",
            Self::UiRenderInvalidConfig { .. } => "LITD-RENDER-UI-INVALID-CONFIG",
            Self::ReferenceSceneInvalidConfig { .. } => {
                "LITD-RENDER-REFERENCE-SCENE-INVALID-CONFIG"
            }
            Self::EditorWorldRendererInvalidConfig { .. } => {
                "LITD-RENDER-EDITOR-WORLD-INVALID-CONFIG"
            }
        }
    }

    pub fn remediation(&self) -> &'static str {
        match self {
            Self::NoAdapter(_) => {
                "Install or enable a Vulkan/DX12-capable GPU/driver; software fallback is disabled."
            }
            Self::SurfaceCreate(_) => {
                "Create the renderer only after a live native window exists, then retry surface creation."
            }
            Self::NoSurfaceAdapter => {
                "Use an adapter that can present to the editor surface; update GPU drivers if none exists."
            }
            Self::RequestAdapter(_) => {
                "Check that a high-performance Vulkan/DX12 adapter is available for the requested surface; update GPU drivers if adapter discovery fails."
            }
            Self::RequestDevice(_) => {
                "Check requested wgpu features/limits against the selected adapter and driver."
            }
            Self::NoSurfaceConfig { .. } => {
                "Resize the window to a supported non-zero client area and re-query surface capabilities."
            }
            Self::InvalidSurfaceSize { .. } => {
                "Ignore zero-size minimize events; configure the surface only after width and height are non-zero."
            }
            Self::SurfaceFrame(_) => {
                "Reconfigure the surface on Lost/Outdated; otherwise stop the frame and report the surface error."
            }
            Self::DuplicateModule(_) => {
                "Register each engine module once with a unique stable name before startup."
            }
            Self::ModuleRegistrationClosed(_) => {
                "Move module registration before AppRuntime::start; runtime module sets are immutable while running."
            }
            Self::AppRuntimeNotStarted => {
                "Call AppRuntime::start successfully before requesting frames."
            }
            Self::UnknownFailLoudProbe(_) => {
                "Use one of: frame-before-start, duplicate-module, registration-after-start."
            }
            Self::LoggingInvalidConfig { .. } => {
                "Use a writable local log path, create its parent directory, and initialize tracing exactly once at process startup."
            }
            Self::InvalidAabb { .. } => {
                "Construct AABBs with min <= max on every axis, or use from_center_half_extents."
            }
            Self::FixedPointDivideByZero => {
                "Check denominators and divisor raw values before fixed-point division."
            }
            Self::FixedPointOverflow { .. } => {
                "Reduce operand magnitude or split the deterministic fixed-point calculation into bounded steps."
            }
            Self::SimInvalidConfig { .. } => {
                "Use a non-zero fixed tick rate and keep deterministic sim configuration inside bounded integer ranges."
            }
            Self::SimCapacityExceeded { .. } => {
                "Raise the fixed sim capacity before startup or reject the spawn request before entering the tick loop."
            }
            Self::SimOrderCapacityExceeded { .. } => {
                "Raise the fixed order capacity for the lockstep frame or split the authored input into more deterministic ticks."
            }
            Self::SimBodyMissing { .. } => {
                "Reject orders for stale or unknown sim bodies before the deterministic frame is executed."
            }
            Self::SimTickOverflow => {
                "End the deterministic run before u64::MAX ticks and persist/restart from a verified snapshot."
            }
            Self::EcsEntityNotAlive { .. } => {
                "Do not use stale entity handles after despawn; resolve a fresh live entity handle first."
            }
            Self::EcsMissingComponent { .. } => {
                "Spawn the entity with the component, or query only archetypes that contain it."
            }
            Self::EcsDuplicateComponent { .. } => {
                "Build bundles with one value per component type; split duplicate state into distinct component types."
            }
            Self::EcsQueryDuplicateComponent { .. } => {
                "Use a single-component query or different component types to avoid aliasing the same column."
            }
            Self::EcsComponentStorageMismatch { .. } => {
                "Treat this as an engine bug: component TypeId and column storage must be created together."
            }
            Self::SceneDuplicateNode { .. } => {
                "Insert each live entity into the scene graph once, then mutate its existing node."
            }
            Self::SceneNodeMissing { .. } => {
                "Insert the entity into the scene graph before parenting, transforming, or reading it."
            }
            Self::SceneParentCycle { .. } => {
                "Choose a parent that is not the child itself or one of the child's descendants."
            }
            Self::ReflectionDuplicateType { .. } => {
                "Register each reflected type once with a stable fully-qualified type name."
            }
            Self::SerializationFailed { .. } => {
                "Fix the reflected type's serde implementation or reject the malformed serialized document."
            }
            Self::SerializedTypeMismatch { .. } => {
                "Deserialize the document as the type named in its header, or reject it before loading."
            }
            Self::SerializedFingerprintMismatch { .. } => {
                "Reject the document and reload from a trusted source; serialized payload bytes changed."
            }
            Self::PbrMaterialInvalidFactor { .. } => {
                "Clamp authoring UI controls to the valid PBR range before submitting material data."
            }
            Self::PbrInvalidVector { .. } => {
                "Normalize non-zero lighting vectors before evaluating or uploading PBR shading data."
            }
            Self::ClusteredLightingInvalidConfig { .. } => {
                "Use positive cluster dimensions, finite view bounds, valid light radii, and normalized non-zero light directions."
            }
            Self::ClusteredLightingClusterOverflow { .. } => {
                "Increase max_lights_per_cluster, reduce overlapping dynamic lights, or split the view into more clusters."
            }
            Self::ShadowInvalidConfig { .. } => {
                "Use finite camera/light vectors, valid cascade settings, and atlas tile sizes that divide the atlas."
            }
            Self::ShadowAtlasOverflow { .. } => {
                "Increase the shadow atlas size, reduce tile size, reduce cascade count, or disable shadows on lower-priority lights."
            }
            Self::PostProcessInvalidConfig { .. } => {
                "Use finite HDR exposure, valid bloom settings, and color-grade/LUT controls inside their authored ranges."
            }
            Self::ScreenSpaceInvalidConfig { .. } => {
                "Use valid SSAO kernels, supported MSAA sample counts, finite TAA settings, and bounded SSR controls."
            }
            Self::BatchingInvalidConfig { .. } => {
                "Submit finite instance bounds, normalized screen rectangles, valid HZB depths, and non-empty mesh/material keys."
            }
            Self::BatchingDrawLimitExceeded { .. } => {
                "Reduce material/mesh fragmentation, raise the draw batch budget, or merge compatible renderer batches."
            }
            Self::ShaderInvalidConfig { .. } => {
                "Provide non-empty WGSL source, valid entry points, bounded variant axes, and readable shader file paths."
            }
            Self::ShaderBindingValidationFailed { .. } => {
                "Keep WGSL @group/@binding declarations, resource kinds, and pipeline layout declarations in lockstep."
            }
            Self::StylizedShaderInvalidConfig { .. } => {
                "Use known stylized presets, complete tweak parameters, finite values, and values inside each preset range."
            }
            Self::CameraInvalidConfig { .. } => {
                "Use finite camera values, non-zero viewport dimensions, valid clipping planes, and ordered world/cinematic bounds."
            }
            Self::UiRenderInvalidConfig { .. } => {
                "Use non-zero viewport and atlas sizes, finite UI rectangles/colors, valid fog grids, and bounded minimap world coordinates."
            }
            Self::ReferenceSceneInvalidConfig { .. } => {
                "Use a non-zero visual target size, valid GPU render/readback resources, and keep reference-scene metrics inside the README-quality comparison bands."
            }
            Self::EditorWorldRendererInvalidConfig { .. } => {
                "Use a non-zero viewport inside the current surface, finite bird-eye camera values, valid indexed mesh buffers, and a live wgpu depth/render pipeline."
            }
        }
    }
}

pub fn log_engine_error(context: &'static str, error: &EngineError) -> ErrorReport {
    let report = error.report();
    tracing::error!(
        context,
        error_code = report.code,
        error_message = %report.message,
        remediation = report.remediation,
        source_error = report.source_error.as_deref().unwrap_or(""),
        "engine failure"
    );
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_module_report_is_structured_and_fix_oriented() {
        let report = EngineError::DuplicateModule("editor.runtime".to_string()).report();
        assert_eq!(report.code, "LITD-APP-DUPLICATE-MODULE");
        assert!(report.message.contains("editor.runtime"));
        assert!(report.remediation.contains("unique stable name"));
        assert!(
            report
                .as_key_values()
                .contains("error_code=LITD-APP-DUPLICATE-MODULE")
        );
    }

    #[test]
    fn frame_before_start_report_says_how_to_fix_it() {
        let report = EngineError::AppRuntimeNotStarted.report();
        assert_eq!(report.code, "LITD-APP-FRAME-BEFORE-START");
        assert!(report.message.contains("before module startup"));
        assert!(report.remediation.contains("AppRuntime::start"));
    }

    #[test]
    fn logging_invalid_config_report_is_structured() {
        let report = EngineError::LoggingInvalidConfig {
            field: "log_file".to_string(),
            reason: "not writable".to_string(),
        }
        .report();
        assert_eq!(report.code, "LITD-FOUNDATION-LOGGING-INVALID-CONFIG");
        assert!(report.message.contains("log_file"));
        assert!(report.remediation.contains("writable local log path"));
    }

    #[test]
    fn invalid_surface_size_report_preserves_dimensions() {
        let report = EngineError::InvalidSurfaceSize {
            width: 0,
            height: 720,
        }
        .report();
        assert_eq!(report.code, "LITD-RENDER-INVALID-SURFACE-SIZE");
        assert!(report.message.contains("0x720"));
        assert!(report.remediation.contains("zero-size"));
    }

    #[test]
    fn fixed_point_divide_by_zero_report_is_structured() {
        let report = EngineError::FixedPointDivideByZero.report();
        assert_eq!(report.code, "LITD-MATH-FIXED-DIVIDE-BY-ZERO");
        assert!(report.remediation.contains("denominators"));
    }

    #[test]
    fn sim_capacity_report_is_structured() {
        let report = EngineError::SimCapacityExceeded { capacity: 4 }.report();
        assert_eq!(report.code, "LITD-SIM-CAPACITY-EXCEEDED");
        assert!(report.message.contains("4"));
        assert!(report.remediation.contains("capacity"));
    }

    #[test]
    fn sim_order_missing_body_report_is_structured() {
        let report = EngineError::SimBodyMissing { id: 42 }.report();
        assert_eq!(report.code, "LITD-SIM-BODY-MISSING");
        assert!(report.message.contains("42"));
        assert!(report.remediation.contains("orders"));
    }

    #[test]
    fn stale_ecs_entity_report_is_structured() {
        let report = EngineError::EcsEntityNotAlive {
            index: 2,
            generation: 1,
        }
        .report();
        assert_eq!(report.code, "LITD-ECS-ENTITY-NOT-ALIVE");
        assert!(report.message.contains("#2v1"));
        assert!(report.remediation.contains("stale entity"));
    }

    #[test]
    fn scene_parent_cycle_report_is_structured() {
        let report = EngineError::SceneParentCycle {
            child: "#1v0".to_string(),
            parent: "#2v0".to_string(),
        }
        .report();
        assert_eq!(report.code, "LITD-SCENE-PARENT-CYCLE");
        assert!(report.message.contains("#1v0"));
        assert!(report.remediation.contains("descendants"));
    }

    #[test]
    fn reflection_type_mismatch_report_is_structured() {
        let report = EngineError::SerializedTypeMismatch {
            expected: "expected.Type".to_string(),
            actual: "actual.Type".to_string(),
        }
        .report();
        assert_eq!(report.code, "LITD-REFLECT-TYPE-MISMATCH");
        assert!(report.message.contains("expected.Type"));
        assert!(report.remediation.contains("reject"));
    }

    #[test]
    fn pbr_invalid_factor_report_is_structured() {
        let report = EngineError::PbrMaterialInvalidFactor {
            field: "roughness_factor",
            value: 0.0,
            min: 0.04,
            max: 1.0,
        }
        .report();
        assert_eq!(report.code, "LITD-RENDER-PBR-INVALID-FACTOR");
        assert!(report.message.contains("roughness_factor"));
        assert!(report.remediation.contains("authoring UI"));
    }

    #[test]
    fn clustered_lighting_overflow_report_is_structured() {
        let report = EngineError::ClusteredLightingClusterOverflow {
            cluster_index: 3,
            max_lights: 8,
        }
        .report();
        assert_eq!(report.code, "LITD-RENDER-CLUSTERED-LIGHTING-OVERFLOW");
        assert!(report.message.contains("cluster 3"));
        assert!(report.remediation.contains("max_lights_per_cluster"));
    }

    #[test]
    fn shadow_atlas_overflow_report_is_structured() {
        let report = EngineError::ShadowAtlasOverflow {
            required_tiles: 11,
            available_tiles: 4,
        }
        .report();
        assert_eq!(report.code, "LITD-RENDER-SHADOW-ATLAS-OVERFLOW");
        assert!(report.message.contains("11"));
        assert!(report.remediation.contains("shadow atlas"));
    }

    #[test]
    fn post_process_invalid_config_report_is_structured() {
        let report = EngineError::PostProcessInvalidConfig {
            field: "color_grade.lut_size".to_string(),
            reason: "must be in range".to_string(),
        }
        .report();
        assert_eq!(report.code, "LITD-RENDER-POST-INVALID-CONFIG");
        assert!(report.message.contains("lut_size"));
        assert!(report.remediation.contains("color-grade"));
    }

    #[test]
    fn screen_space_invalid_config_report_is_structured() {
        let report = EngineError::ScreenSpaceInvalidConfig {
            field: "aa.msaa_samples".to_string(),
            reason: "must be supported".to_string(),
        }
        .report();
        assert_eq!(report.code, "LITD-RENDER-SCREEN-SPACE-INVALID-CONFIG");
        assert!(report.message.contains("msaa_samples"));
        assert!(report.remediation.contains("MSAA"));
    }

    #[test]
    fn batching_draw_limit_report_is_structured() {
        let report = EngineError::BatchingDrawLimitExceeded {
            draw_count: 9,
            max_draws: 4,
        }
        .report();
        assert_eq!(report.code, "LITD-RENDER-BATCHING-DRAW-LIMIT");
        assert!(report.message.contains("9"));
        assert!(report.remediation.contains("draw batch budget"));
    }

    #[test]
    fn shader_binding_report_is_structured() {
        let report = EngineError::ShaderBindingValidationFailed {
            shader_id: "litd.test.shader".to_string(),
            binding: "group=1,binding=0".to_string(),
            reason: "missing from pipeline layout".to_string(),
        }
        .report();
        assert_eq!(report.code, "LITD-RENDER-SHADER-BINDING-VALIDATION");
        assert!(report.message.contains("litd.test.shader"));
        assert!(report.remediation.contains("pipeline layout"));
    }

    #[test]
    fn stylized_shader_report_is_structured() {
        let report = EngineError::StylizedShaderInvalidConfig {
            preset: "water".to_string(),
            field: "wave_strength".to_string(),
            reason: "outside range".to_string(),
        }
        .report();
        assert_eq!(report.code, "LITD-RENDER-STYLIZED-SHADER-INVALID-CONFIG");
        assert!(report.message.contains("water"));
        assert!(report.remediation.contains("preset range"));
    }

    #[test]
    fn camera_invalid_config_report_is_structured() {
        let report = EngineError::CameraInvalidConfig {
            field: "near_far".to_string(),
            reason: "near must be less than far".to_string(),
        }
        .report();
        assert_eq!(report.code, "LITD-RENDER-CAMERA-INVALID-CONFIG");
        assert!(report.message.contains("near_far"));
        assert!(report.remediation.contains("clipping"));
    }

    #[test]
    fn ui_render_invalid_config_report_is_structured() {
        let report = EngineError::UiRenderInvalidConfig {
            field: "viewport".to_string(),
            reason: "width must be non-zero".to_string(),
        }
        .report();
        assert_eq!(report.code, "LITD-RENDER-UI-INVALID-CONFIG");
        assert!(report.message.contains("viewport"));
        assert!(report.remediation.contains("fog grids"));
    }

    #[test]
    fn reference_scene_invalid_config_report_is_structured() {
        let report = EngineError::ReferenceSceneInvalidConfig {
            field: "visual_target.width".to_string(),
            reason: "must be non-zero".to_string(),
        }
        .report();
        assert_eq!(report.code, "LITD-RENDER-REFERENCE-SCENE-INVALID-CONFIG");
        assert!(report.message.contains("visual_target.width"));
        assert!(report.remediation.contains("README-quality"));
    }

    #[test]
    fn editor_world_renderer_invalid_config_report_is_structured() {
        let report = EngineError::EditorWorldRendererInvalidConfig {
            field: "viewport_rect".to_string(),
            reason: "width and height must be non-zero".to_string(),
        }
        .report();
        assert_eq!(report.code, "LITD-RENDER-EDITOR-WORLD-INVALID-CONFIG");
        assert!(report.message.contains("viewport_rect"));
        assert!(report.remediation.contains("bird-eye camera"));
    }
}
