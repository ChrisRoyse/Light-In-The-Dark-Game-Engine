//! Two-phase Hi-Z occlusion culling with a GPU-driven multi-draw-indirect submission
//! path and an explicit CPU-culled non-indirect alternate path (issue #1740).
//!
//! ## The algorithm (Aaltonen & Haar, SIGGRAPH 2015)
//!
//! - **Phase 1** re-draws the set that was visible *last* frame. Those surfaces are the
//!   occluders: their depth is rasterized into a buffer from which the [`HiZPyramid`] is
//!   built. On the first frame the previous set is empty, so the pyramid is all-far and
//!   nothing is culled -- everything draws, exactly like the brute-force reference.
//! - **Phase 2** re-tests *every* frustum-visible instance against the pyramid and draws
//!   only those that are visible now but were **not** already drawn in phase 1 (the
//!   "newly disoccluded" set). Instances that are frustum-visible, were not drawn in
//!   phase 1, and are occluded by the pyramid are the ones the pipeline skips.
//!
//! This is deliberately **not** the Nanite path: no 64-bit visibility buffer, no compute
//! software rasterizer, no mesh shaders -- those are blocked or fragile on the min-spec
//! DX12 iGPUs this engine must ship on (issue #1740 body).
//!
//! ## Submission paths (explicit flag, not a silent fallback)
//!
//! [`DrawSubmission`] selects how the identical resolved draw set is submitted:
//! - [`DrawSubmission::GpuIndirect`] emits [`IndirectDrawCommand`]s plus a draw-count
//!   value for `multi_draw_indirect_count` -- the GPU-driven path.
//! - [`DrawSubmission::CpuNonIndirect`] emits an explicit list of CPU-issued direct
//!   draws. This is the flagged mitigation for the July-2026 Intel advisory
//!   (indirect-draw workloads hang UHD 7xx / Iris Xe with `DEVICE_REMOVED`, no fix); the
//!   quality scale or `#1470` rig can force it. It is a first-class alternate path that
//!   errors loudly on misuse, never a fallback that silently swallows a failure.
//!
//! Both paths resolve the identical visible set, proven by the FSV image-hash equality.

use crate::{
    EngineError,
    render::{
        batching::{
            BatchKey, BatchingSettings, DrawBatch, Frustum, IndirectDrawCommand, RenderInstance,
        },
        hiz_pyramid::{DepthBuffer, HiZPyramid},
    },
};
use std::collections::{BTreeMap, BTreeSet};

/// GPU lowering of the Hi-Z max-reduction downsample. The CPU model [`HiZPyramid::build`]
/// is the FSV source of truth; this shader mirrors it for the GPU-driven path.
pub const HIZ_PYRAMID_WGSL: &str = include_str!("hiz_pyramid.wgsl");

/// GPU lowering of the phase-2 occlusion cull that fills the `multi_draw_indirect_count`
/// command + count buffers. The CPU model [`plan_two_phase`] is the FSV source of truth.
pub const TWO_PHASE_CULL_WGSL: &str = include_str!("two_phase_cull.wgsl");

/// How the resolved draw set is submitted to the GPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawSubmission {
    /// GPU-driven: `multi_draw_indirect(_count)` over a GPU-filled command buffer.
    GpuIndirect,
    /// CPU-culled, one direct draw per batch. Flagged Intel-iGPU mitigation.
    CpuNonIndirect,
}

/// Settings for a two-phase cull, wrapping the shared batching config plus the target
/// resolution the Hi-Z depth buffer is rasterized at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TwoPhaseSettings {
    pub batching: BatchingSettings,
    pub submission: DrawSubmission,
    /// Hi-Z base resolution. Occlusion is done at a downsampled proxy resolution
    /// (1/8..1/16 of screen is ample -- DICE BF3 / natillum), not full framebuffer res.
    pub hiz_width: u32,
    pub hiz_height: u32,
}

impl TwoPhaseSettings {
    fn validate(&self) -> Result<(), EngineError> {
        self.batching.validate()?;
        if self.hiz_width == 0 || self.hiz_height == 0 {
            return Err(invalid("settings.hiz_dimensions", "must be non-zero"));
        }
        Ok(())
    }
}

/// Resolved plan for one two-phase frame.
#[derive(Debug, Clone, PartialEq)]
pub struct TwoPhasePlan {
    /// Frustum-visible ids that were visible last frame and are re-drawn to seed Hi-Z.
    pub phase1_draw_ids: Vec<u64>,
    /// Newly-disoccluded ids drawn in phase 2 (visible now, not drawn in phase 1).
    pub phase2_draw_ids: Vec<u64>,
    /// Frustum-visible, not previously visible, and occluded by Hi-Z -- skipped.
    pub occlusion_culled_ids: Vec<u64>,
    /// Ids rejected by frustum culling before occlusion is even considered.
    pub frustum_culled_ids: Vec<u64>,
    /// The full resolved draw set (`phase1 ∪ phase2`), sorted -- what actually renders.
    pub total_draw_ids: Vec<u64>,
    /// Deterministic mesh/material batching of `total_draw_ids` (common to both paths).
    pub draw_batches: Vec<DrawBatch>,
    /// Which submission path produced this plan.
    pub submission: DrawSubmission,
    /// GPU path only: one indirect command per batch (empty for the CPU path).
    pub indirect_commands: Vec<IndirectDrawCommand>,
    /// GPU path only: the `multi_draw_indirect_count` draw-count value.
    pub indirect_draw_count: u32,
    /// CPU path only: explicit direct draws (empty for the GPU path).
    pub direct_draws: Vec<DrawBatch>,
}

/// Runs a two-phase Hi-Z occlusion cull.
///
/// `previous_visible` is last frame's resolved `total_draw_ids`; every entry must be an
/// id present in `instances` (loud error otherwise -- a stale id would silently corrupt
/// the occluder set). Pass an empty slice for the first frame.
pub fn plan_two_phase(
    settings: TwoPhaseSettings,
    frustum: &Frustum,
    instances: &[RenderInstance],
    previous_visible: &[u64],
) -> Result<TwoPhasePlan, EngineError> {
    settings.validate()?;
    frustum.validate()?;
    for (index, instance) in instances.iter().enumerate() {
        instance.validate(index)?;
    }

    let id_set: BTreeSet<u64> = instances.iter().map(|i| i.id).collect();
    let previous: BTreeSet<u64> = previous_visible.iter().copied().collect();
    if let Some(&stale) = previous.iter().find(|id| !id_set.contains(id)) {
        return Err(invalid(
            "previous_visible",
            format!("id {stale} is not present in the current instance set"),
        ));
    }

    // Frustum phase: partition current instances.
    let mut frustum_culled_ids = Vec::new();
    let mut frustum_visible: Vec<&RenderInstance> = Vec::new();
    for instance in instances {
        if frustum.contains_aabb(instance.world_bounds) {
            frustum_visible.push(instance);
        } else {
            frustum_culled_ids.push(instance.id);
        }
    }

    // Phase 1: rasterize last frame's visible surfaces into the Hi-Z depth buffer.
    let mut phase1_draw_ids = Vec::new();
    let mut depth = DepthBuffer::new_far(settings.hiz_width, settings.hiz_height);
    for instance in &frustum_visible {
        if previous.contains(&instance.id) {
            phase1_draw_ids.push(instance.id);
            depth.raster_rect(instance.screen_rect, instance.nearest_depth);
        }
    }
    let pyramid = HiZPyramid::build(&depth);

    // Phase 2: re-test every frustum-visible instance against the pyramid.
    let bias = settings.batching.occlusion_bias;
    let hzb_on = settings.batching.hzb_enabled;
    let mut phase2_draw_ids = Vec::new();
    let mut occlusion_culled_ids = Vec::new();
    for instance in &frustum_visible {
        if previous.contains(&instance.id) {
            continue; // already resolved in phase 1
        }
        let occluded =
            hzb_on && instance.nearest_depth > pyramid.max_over_rect(instance.screen_rect) + bias;
        if occluded {
            occlusion_culled_ids.push(instance.id);
        } else {
            phase2_draw_ids.push(instance.id);
        }
    }

    let mut total_draw_ids = phase1_draw_ids.clone();
    total_draw_ids.extend_from_slice(&phase2_draw_ids);
    total_draw_ids.sort_unstable();

    // Deterministic mesh/material batching of the resolved draw set.
    let by_id: BTreeMap<u64, &RenderInstance> = instances.iter().map(|i| (i.id, i)).collect();
    let draw_batches = group_batches(&settings.batching, &total_draw_ids, &by_id)?;

    let (indirect_commands, indirect_draw_count, direct_draws) = match settings.submission {
        DrawSubmission::GpuIndirect => {
            let commands = indirect_from_batches(&draw_batches);
            let count = u32::try_from(commands.len())
                .map_err(|_| invalid("indirect.draw_count", "batch count exceeds u32"))?;
            (commands, count, Vec::new())
        }
        DrawSubmission::CpuNonIndirect => (Vec::new(), 0, draw_batches.clone()),
    };

    Ok(TwoPhasePlan {
        phase1_draw_ids,
        phase2_draw_ids,
        occlusion_culled_ids,
        frustum_culled_ids,
        total_draw_ids,
        draw_batches,
        submission: settings.submission,
        indirect_commands,
        indirect_draw_count,
        direct_draws,
    })
}

/// Groups the resolved draw ids into deterministic `(mesh_id, material_id)` batches with
/// stable `first_instance` offsets. Mirrors `batching::build_batch_plan`'s emit order so
/// the two culling entry points agree bit-for-bit.
fn group_batches(
    settings: &BatchingSettings,
    total_draw_ids: &[u64],
    by_id: &BTreeMap<u64, &RenderInstance>,
) -> Result<Vec<DrawBatch>, EngineError> {
    let mut groups: BTreeMap<(&str, &str), (Vec<u64>, u32)> = BTreeMap::new();
    for &id in total_draw_ids {
        let inst = by_id.get(&id).expect("total_draw_ids drawn from instances");
        let key = (inst.mesh_id.as_str(), inst.material_id.as_str());
        let entry = groups
            .entry(key)
            .or_insert_with(|| (Vec::new(), inst.index_count));
        if entry.1 != inst.index_count {
            return Err(invalid(
                format!("instances[{id}].index_count"),
                "instances sharing a mesh/material batch must share index_count",
            ));
        }
        entry.0.push(id);
    }
    if groups.len() > settings.max_draw_batches {
        return Err(EngineError::BatchingDrawLimitExceeded {
            draw_count: groups.len(),
            max_draws: settings.max_draw_batches,
        });
    }

    let mut draw_batches = Vec::with_capacity(groups.len());
    let mut first_instance = 0u32;
    for ((mesh_id, material_id), (instance_ids, index_count)) in groups {
        let count = u32::try_from(instance_ids.len())
            .map_err(|_| invalid("batch.instance_count", "does not fit in u32"))?;
        draw_batches.push(DrawBatch {
            key: BatchKey {
                mesh_id: mesh_id.to_string(),
                material_id: material_id.to_string(),
            },
            instance_ids,
            index_count,
            first_instance,
        });
        first_instance = first_instance
            .checked_add(count)
            .ok_or_else(|| invalid("batch.first_instance", "instance offset overflowed"))?;
    }
    Ok(draw_batches)
}

fn indirect_from_batches(draw_batches: &[DrawBatch]) -> Vec<IndirectDrawCommand> {
    draw_batches
        .iter()
        .map(|batch| IndirectDrawCommand {
            index_count: batch.index_count,
            instance_count: batch.instance_ids.len() as u32,
            first_index: 0,
            base_vertex: 0,
            first_instance: batch.first_instance,
        })
        .collect()
}

fn invalid(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::BatchingInvalidConfig {
        field: field.into(),
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "two_phase_occlusion_tests.rs"]
mod tests;
