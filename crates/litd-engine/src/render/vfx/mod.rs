//! Presentation-only VFX effect assets and lifecycle module validation.

mod store;
mod types;
mod validation;
mod validation_rules;

pub use store::{VfxEffectFileReadback, effect_to_json_bytes, read_effect_json, write_effect_json};
pub use types::{
    VFX_EFFECT_SCHEMA_VERSION, VFX_MAX_CURVE_POINTS, VFX_MAX_EMITTERS, VFX_MAX_GRADIENT_STOPS,
    VFX_MAX_OUTPUTS_PER_EMITTER, VFX_MAX_PARTICLES_PER_EFFECT, VFX_MAX_PARTICLES_PER_EMITTER,
    VfxBlendMode, VfxColor, VfxCurve, VfxCurvePoint, VfxEffectAsset, VfxEmitter, VfxGradient,
    VfxGradientStop, VfxInitializeModule, VfxOutputModule, VfxRange, VfxShape, VfxSpawnModule,
    VfxUpdateModule, VfxVelocity,
};
pub use validation::{VfxValidationLimits, VfxValidationReport, validate_effect};

use crate::EngineError;

pub(crate) fn invalid_vfx_error(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> EngineError {
    EngineError::VfxInvalidConfig {
        field: format!("render.vfx.{}", field.into()),
        reason: reason.into(),
    }
}

pub(crate) fn invalid_vfx<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(invalid_vfx_error(field, reason))
}

#[cfg(test)]
mod tests;
