//! FSV gallery: build a scene with one entity per concealment state and produce
//! a structured, readback-friendly report of pipeline / bind-group creation and
//! per-state draw evidence (#800, #1627). This is the source of truth the FSV
//! example writes to a file and independently reads back.

use serde::{Deserialize, Serialize};

use crate::{EngineError, render::shader::ShaderSystemSettings};

use super::library::{ConcealmentVfxLibrary, build_concealment_vfx_library};
use super::params::{default_material, validate_material};
use super::state::ConcealmentVfxState;
use super::{CONCEALMENT_EFFECTS_WGSL, invalid_concealment};

/// Per-state gallery evidence: the pipeline/bind-group facts plus a per-entity
/// draw count for the state, all independently readable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConcealmentGalleryEntry {
    pub state_id: String,
    pub display_name: String,
    pub fragment_entry: String,
    pub pass_id: String,
    pub shader_id: String,
    pub source_hash: String,
    pub binding_count: usize,
    pub variant_count: usize,
    pub pipeline_fingerprint: String,
    pub parameter_count: usize,
    pub default_material_valid: bool,
    /// Geometry draw calls for one entity in this state (base + stencil re-draw).
    pub draw_calls: u32,
    /// Shared full-screen passes the state requires (e.g. a grab-pass copy).
    pub full_screen_passes: u32,
    pub texture_samples_per_fragment: u32,
    pub overdraw_factor: f32,
    pub per_frame_heap_allocations: u32,
    pub est_min_spec_cost_us: f32,
}

/// The whole gallery readback.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConcealmentGalleryReadback {
    pub state_count: usize,
    pub state_ids: String,
    pub entries: Vec<ConcealmentGalleryEntry>,
    /// Count of distinct pipeline fingerprints (proves one pipeline per state).
    pub distinct_pipeline_count: usize,
    pub distinct_bind_group_layouts: usize,
    pub total_draw_calls: u32,
    pub total_full_screen_passes: u32,
    pub total_variant_count: usize,
    pub total_est_cost_us: f32,
    pub frame_budget_us: f32,
    pub within_min_spec_budget: bool,
    pub all_alloc_free: bool,
    pub wgsl_source_bytes: usize,
    pub wgsl_source_hash: String,
}

/// Build the concealment VFX gallery readback (one entity per state).
pub fn build_concealment_gallery_readback(
    settings: ShaderSystemSettings,
) -> Result<ConcealmentGalleryReadback, EngineError> {
    let library = build_concealment_vfx_library(settings)?;
    build_gallery_from_library(&library)
}

fn build_gallery_from_library(
    library: &ConcealmentVfxLibrary,
) -> Result<ConcealmentGalleryReadback, EngineError> {
    if library.plans.is_empty() {
        return invalid_concealment("gallery", "plans", "library produced no states");
    }
    let mut entries = Vec::with_capacity(library.plans.len());
    let mut fingerprints = std::collections::BTreeSet::new();
    let mut bind_group_layouts = std::collections::BTreeSet::new();
    let mut total_draw_calls = 0u32;
    let mut total_full_screen_passes = 0u32;
    for plan in &library.plans {
        let material = default_material(plan.state);
        validate_material(&material)?;
        let fingerprint = plan.pipeline_fingerprint();
        fingerprints.insert(fingerprint.clone());
        bind_group_layouts.insert(
            plan.shader_plan
                .bindings
                .iter()
                .map(|binding| binding.label())
                .collect::<Vec<_>>()
                .join(","),
        );
        let draw_calls = 1 + plan.cost.extra_geometry_passes;
        total_draw_calls += draw_calls;
        total_full_screen_passes += plan.cost.extra_full_screen_passes;
        entries.push(ConcealmentGalleryEntry {
            state_id: plan.state.id().to_string(),
            display_name: plan.state.display_name().to_string(),
            fragment_entry: plan.fragment_entry.clone(),
            pass_id: plan.pass.id().to_string(),
            shader_id: plan.shader_plan.id.clone(),
            source_hash: plan.shader_plan.source_hash.clone(),
            binding_count: plan.shader_plan.bindings.len(),
            variant_count: plan.shader_plan.variants.len(),
            pipeline_fingerprint: fingerprint,
            parameter_count: plan.parameters.len(),
            default_material_valid: true,
            draw_calls,
            full_screen_passes: plan.cost.extra_full_screen_passes,
            texture_samples_per_fragment: plan.cost.texture_samples_per_fragment,
            overdraw_factor: plan.cost.overdraw_factor,
            per_frame_heap_allocations: plan.cost.per_frame_heap_allocations,
            est_min_spec_cost_us: plan.cost.est_min_spec_cost_us,
        });
    }
    Ok(ConcealmentGalleryReadback {
        state_count: library.state_count(),
        state_ids: library.state_ids(),
        entries,
        distinct_pipeline_count: fingerprints.len(),
        distinct_bind_group_layouts: bind_group_layouts.len(),
        total_draw_calls,
        total_full_screen_passes,
        total_variant_count: library.total_variant_count(),
        total_est_cost_us: library.total_est_cost_us(),
        frame_budget_us: super::cost::CONCEALMENT_VFX_FRAME_BUDGET_US,
        within_min_spec_budget: library.within_min_spec_budget(),
        all_alloc_free: library.all_alloc_free(),
        wgsl_source_bytes: CONCEALMENT_EFFECTS_WGSL.len(),
        wgsl_source_hash: litd_hash::fnv1a64_hex(CONCEALMENT_EFFECTS_WGSL.as_bytes()),
    })
}

impl ConcealmentGalleryReadback {
    /// Look up one state's gallery entry (loud `None` if absent).
    pub fn entry(&self, state: ConcealmentVfxState) -> Option<&ConcealmentGalleryEntry> {
        let id = state.id();
        self.entries.iter().find(|entry| entry.state_id == id)
    }
}
