//! Data-driven tweak parameters for concealment VFX states.
//!
//! A [`ConcealmentMaterial`] is the plain-data driver gameplay hands the
//! renderer: a state id plus a bag of scalar/color/toggle values. Validation is
//! loud and structured so a bad drive value fails at author/apply time, never as
//! a silent render glitch.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::EngineError;

use super::state::ConcealmentVfxState;
use super::{ConcealmentParamValue, invalid_concealment};

/// The kind of a tweakable parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConcealmentParamKind {
    Scalar,
    Color,
    Toggle,
}

/// A named tweak parameter with a default and (for scalars) an inclusive range.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConcealmentParam {
    pub name: String,
    pub kind: ConcealmentParamKind,
    pub default: ConcealmentParamValue,
    pub range: Option<[f32; 2]>,
}

/// A fully-specified drive for one state: every declared parameter has a value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConcealmentMaterial {
    pub state: ConcealmentVfxState,
    pub values: BTreeMap<String, ConcealmentParamValue>,
}

pub(super) fn scalar(name: &str, default: f32, min: f32, max: f32) -> ConcealmentParam {
    ConcealmentParam {
        name: name.to_string(),
        kind: ConcealmentParamKind::Scalar,
        default: ConcealmentParamValue::Scalar(default),
        range: Some([min, max]),
    }
}

pub(super) fn color(name: &str, default: [f32; 4]) -> ConcealmentParam {
    ConcealmentParam {
        name: name.to_string(),
        kind: ConcealmentParamKind::Color,
        default: ConcealmentParamValue::Color(default),
        range: None,
    }
}

pub(super) fn toggle(name: &str, default: bool) -> ConcealmentParam {
    ConcealmentParam {
        name: name.to_string(),
        kind: ConcealmentParamKind::Toggle,
        default: ConcealmentParamValue::Toggle(default),
        range: None,
    }
}

/// The tweak parameters for a concealment state, in declaration order.
pub fn parameters_for(state: ConcealmentVfxState) -> Vec<ConcealmentParam> {
    match state {
        ConcealmentVfxState::CamouflageBlend => vec![
            color("body_color", [0.42, 0.40, 0.34, 1.0]),
            color("terrain_tint", [0.36, 0.44, 0.28, 1.0]),
            scalar("blend_strength", 0.75, 0.0, 1.0),
            scalar("lod_bias", 0.0, -2.0, 2.0),
        ],
        ConcealmentVfxState::DetectedShimmer => vec![
            color("rim_color", [0.55, 0.75, 1.0, 1.0]),
            scalar("distortion", 0.018, 0.0, 0.1),
            scalar("shimmer_speed", 3.0, 0.0, 12.0),
            // Chromatic aberration; 0 on LOW quality, small on HIGH.
            scalar("chroma_aberration", 0.004, 0.0, 0.02),
        ],
        ConcealmentVfxState::DuoDimensionFlatten => vec![
            color("body_color", [0.60, 0.62, 0.74, 1.0]),
            color("seam_color", [0.85, 0.92, 1.0, 1.0]),
            scalar("desaturate", 0.7, 0.0, 1.0),
            scalar("seam_thinness", 0.02, 0.002, 0.2),
        ],
        ConcealmentVfxState::FaerieFireOutline => vec![
            color("rim_color", [0.35, 1.0, 0.55, 1.0]),
            scalar("rim_intensity", 2.5, 0.0, 8.0),
            scalar("pulse_speed", 3.0, 0.0, 12.0),
        ],
        ConcealmentVfxState::FaerieFogBurst => vec![
            color("fog_color", [0.55, 0.95, 0.70, 1.0]),
            scalar("density", 0.65, 0.0, 1.0),
            scalar("scroll_speed", 0.35, 0.0, 4.0),
        ],
        ConcealmentVfxState::TreeformSwap => vec![
            color("bark_color", [0.32, 0.24, 0.16, 1.0]),
            color("edge_color", [0.45, 0.70, 0.30, 1.0]),
            scalar("grow_progress", 1.0, 0.0, 1.0),
            scalar("dissolve_edge", 0.08, 0.001, 0.4),
        ],
        ConcealmentVfxState::DenialVolume => vec![
            color("smoke_color", [0.30, 0.30, 0.33, 1.0]),
            scalar("density", 0.8, 0.0, 1.0),
            scalar("turbulence", 0.25, 0.0, 4.0),
        ],
        ConcealmentVfxState::MaterializeTransition => vec![
            color("body_color", [0.70, 0.72, 0.80, 1.0]),
            color("edge_color", [0.60, 0.85, 1.0, 1.0]),
            scalar("progress", 1.0, 0.0, 1.0),
            scalar("edge_width", 0.10, 0.001, 0.4),
        ],
        ConcealmentVfxState::ShadowCrouchDarken => vec![
            color("body_color", [0.55, 0.55, 0.60, 1.0]),
            color("ambient_tint", [0.05, 0.06, 0.09, 1.0]),
            scalar("darken", 0.65, 0.0, 1.0),
        ],
        ConcealmentVfxState::TrackTrail => vec![
            color("fresh_tint", [0.20, 0.16, 0.12, 1.0]),
            color("aged_tint", [0.34, 0.32, 0.26, 1.0]),
            scalar("age", 0.0, 0.0, 1.0),
        ],
    }
}

/// The default material (every declared parameter set to its default value).
pub fn default_material(state: ConcealmentVfxState) -> ConcealmentMaterial {
    ConcealmentMaterial {
        state,
        values: parameters_for(state)
            .into_iter()
            .map(|param| (param.name, param.default))
            .collect(),
    }
}

/// Validate that a material fully and correctly drives its state.
pub fn validate_material(material: &ConcealmentMaterial) -> Result<(), EngineError> {
    let params = parameters_for(material.state);
    let state_id = material.state.id();
    for key in material.values.keys() {
        if !params.iter().any(|param| &param.name == key) {
            return invalid_concealment(state_id, key.clone(), "unknown tweak parameter");
        }
    }
    for param in &params {
        let Some(value) = material.values.get(&param.name) else {
            return invalid_concealment(state_id, param.name.clone(), "missing parameter");
        };
        validate_value(state_id, param, value)?;
    }
    Ok(())
}

fn validate_value(
    state_id: &str,
    param: &ConcealmentParam,
    value: &ConcealmentParamValue,
) -> Result<(), EngineError> {
    match (param.kind, value) {
        (ConcealmentParamKind::Scalar, ConcealmentParamValue::Scalar(value)) => {
            let [min, max] = param.range.unwrap_or([f32::NEG_INFINITY, f32::INFINITY]);
            if !value.is_finite() || *value < min || *value > max {
                return invalid_concealment(state_id, param.name.clone(), "scalar outside range");
            }
        }
        (ConcealmentParamKind::Color, ConcealmentParamValue::Color(channels)) => {
            if channels
                .iter()
                .any(|channel| !channel.is_finite() || *channel < 0.0 || *channel > 1.0)
            {
                return invalid_concealment(
                    state_id,
                    param.name.clone(),
                    "color channels must be 0..=1",
                );
            }
        }
        (ConcealmentParamKind::Toggle, ConcealmentParamValue::Toggle(_)) => {}
        _ => return invalid_concealment(state_id, param.name.clone(), "value type mismatch"),
    }
    Ok(())
}
