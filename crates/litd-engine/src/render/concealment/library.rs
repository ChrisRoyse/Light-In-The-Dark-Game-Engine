//! Builds the concealment VFX shader library: one validated shader plan per
//! state, plus the shared bind-group layout and per-state pipeline fingerprints
//! used as FSV evidence.

use serde::{Deserialize, Serialize};

use crate::{
    EngineError,
    render::shader::{
        BindingDecl, BindingKind, ShaderEntryPoints, ShaderPlan, ShaderSource, ShaderStage,
        ShaderSystemSettings, VariantAxis, build_shader_plan,
    },
};

use super::cost::{CONCEALMENT_VFX_FRAME_BUDGET_US, ConcealmentCost, cost_for};
use super::params::{ConcealmentParam, parameters_for};
use super::state::{CONCEALMENT_VFX_STATES, ConcealmentPass, ConcealmentVfxState};
use super::{CONCEALMENT_EFFECTS_WGSL, invalid_concealment};

/// A built, statically-validated concealment effect: its data vocabulary plus
/// the compiled shader plan (variants, bindings, entry points, source hash).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConcealmentVfxPlan {
    pub state: ConcealmentVfxState,
    pub pass: ConcealmentPass,
    pub fragment_entry: String,
    pub parameters: Vec<ConcealmentParam>,
    pub variant_axes: Vec<VariantAxis>,
    pub cost: ConcealmentCost,
    pub shader_plan: ShaderPlan,
}

impl ConcealmentVfxPlan {
    /// A stable per-state pipeline/bind-group fingerprint. All states share one
    /// WGSL module (identical `shader_plan.source_hash`), so distinct render
    /// pipelines are proven by this fingerprint over entry point + pass + variant
    /// keys + binding layout — the FSV evidence of distinct pipeline creation.
    pub fn pipeline_fingerprint(&self) -> String {
        let mut acc = String::new();
        acc.push_str(&self.shader_plan.id);
        acc.push('|');
        acc.push_str(&self.fragment_entry);
        acc.push('|');
        acc.push_str(self.pass.id());
        acc.push('|');
        acc.push_str(&self.shader_plan.source_hash);
        for variant in &self.shader_plan.variants {
            acc.push('|');
            acc.push_str(&variant.key);
        }
        for binding in &self.shader_plan.bindings {
            acc.push('#');
            acc.push_str(&binding.label());
        }
        litd_hash::fnv1a64_hex(acc.as_bytes())
    }
}

/// The full concealment VFX library — every state, built once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConcealmentVfxLibrary {
    pub plans: Vec<ConcealmentVfxPlan>,
}

impl ConcealmentVfxLibrary {
    pub fn state_count(&self) -> usize {
        self.plans.len()
    }

    pub fn find(&self, state: ConcealmentVfxState) -> Option<&ConcealmentVfxPlan> {
        self.plans.iter().find(|plan| plan.state == state)
    }

    pub fn state_ids(&self) -> String {
        self.plans
            .iter()
            .map(|plan| plan.state.id())
            .collect::<Vec<_>>()
            .join("|")
    }

    pub fn total_variant_count(&self) -> usize {
        self.plans
            .iter()
            .map(|plan| plan.shader_plan.variants.len())
            .sum()
    }

    /// Sum of every state's single-instance min-spec cost estimate (worst case:
    /// each concealment effect rendered once in a frame).
    pub fn total_est_cost_us(&self) -> f32 {
        self.plans
            .iter()
            .map(|plan| plan.cost.est_min_spec_cost_us)
            .sum()
    }

    /// True iff the whole layer fits its min-spec frame-budget slice (#928).
    pub fn within_min_spec_budget(&self) -> bool {
        self.total_est_cost_us() <= CONCEALMENT_VFX_FRAME_BUDGET_US
    }

    /// True iff every effect honors the zero-per-frame-allocation contract.
    pub fn all_alloc_free(&self) -> bool {
        self.plans.iter().all(|plan| plan.cost.is_alloc_free())
    }
}

/// The shared bind-group layout for every concealment effect. Kept uniform (as
/// in the stylized preset library) so one pipeline layout serves every state:
/// the sampled texture is the scene grab, terrain albedo, or noise atlas per
/// pass, and the params uniform carries the drive values.
pub fn concealment_bindings() -> Vec<BindingDecl> {
    vec![
        BindingDecl::new(
            0,
            0,
            vec![ShaderStage::Vertex, ShaderStage::Fragment],
            BindingKind::UniformBuffer,
        ),
        BindingDecl::new(1, 0, vec![ShaderStage::Fragment], BindingKind::Texture),
        BindingDecl::new(1, 1, vec![ShaderStage::Fragment], BindingKind::Sampler),
        BindingDecl::new(
            2,
            0,
            vec![ShaderStage::Fragment],
            BindingKind::UniformBuffer,
        ),
    ]
}

/// The min-spec quality/feature variant axes for a state. Every state carries a
/// QUALITY axis for the graphics quality scale; refraction and volumetrics add a
/// feature toggle that maps to a scalar amount in the shader.
pub fn variant_axes_for(state: ConcealmentVfxState) -> Vec<VariantAxis> {
    let mut axes = vec![VariantAxis::new("QUALITY", vec!["LOW", "HIGH"])];
    match state.pass() {
        ConcealmentPass::ScreenSpaceRefraction => {
            axes.push(VariantAxis::new("CHROMA", vec!["OFF", "ON"]));
        }
        ConcealmentPass::VolumetricBillboard => {
            axes.push(VariantAxis::new("SOFT_EDGE", vec!["OFF", "ON"]));
        }
        _ => {}
    }
    axes
}

/// Build the full concealment VFX library and statically validate each shader.
pub fn build_concealment_vfx_library(
    settings: ShaderSystemSettings,
) -> Result<ConcealmentVfxLibrary, EngineError> {
    let bindings = concealment_bindings();
    let mut plans = Vec::with_capacity(CONCEALMENT_VFX_STATES.len());
    for state in CONCEALMENT_VFX_STATES {
        let parameters = parameters_for(state);
        if parameters.is_empty() {
            return invalid_concealment(state.id(), "parameters", "must not be empty");
        }
        let variant_axes = variant_axes_for(state);
        let source = ShaderSource::new(
            format!("litd.conceal.{}", state.id()),
            CONCEALMENT_EFFECTS_WGSL,
            ShaderEntryPoints::graphics("litd_conceal_vs", state.fragment_entry()),
        )
        .with_bindings(bindings.clone())
        .with_variant_axes(variant_axes.clone());
        let shader_plan = build_shader_plan(settings, &source, &bindings)?;
        plans.push(ConcealmentVfxPlan {
            state,
            pass: state.pass(),
            fragment_entry: state.fragment_entry().to_string(),
            parameters,
            variant_axes,
            cost: cost_for(state),
            shader_plan,
        });
    }
    Ok(ConcealmentVfxLibrary { plans })
}
