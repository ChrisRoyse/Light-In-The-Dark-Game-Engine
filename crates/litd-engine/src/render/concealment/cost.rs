//! Design-time min-spec render-cost model for concealment VFX (#928, #1627).
//!
//! Every effect must fit the PLAYER tier (~60 fps @ 1080p on RX 6600 / GTX
//! 1660-class, a 16.6 ms frame). These are DESIGN ESTIMATES that encode the
//! cost contract of each technique — no per-frame heap allocations, bounded
//! overdraw, bounded extra passes. Measured GPU timings are a separate
//! main-session pixel/perf FSV (this module cannot measure a real 5090/min-spec
//! frame headlessly). The estimates let the library assert, at build time, that
//! the whole concealment layer stays inside its slice of the frame budget so a
//! future hot-path wiring starts from a costed design.

use serde::{Deserialize, Serialize};

use super::state::{ConcealmentPass, ConcealmentVfxState};

/// Microsecond slice of a 1080p min-spec frame reserved for the entire
/// concealment VFX layer (2.0 ms of ~16.6 ms, ~12%). The sum of every state's
/// single-instance estimate must stay under this; enforced in library tests.
pub const CONCEALMENT_VFX_FRAME_BUDGET_US: f32 = 2000.0;

/// Per-effect render-cost estimate and the invariants it commits to.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ConcealmentCost {
    /// Extra full-screen passes (e.g. a shared grab-pass copy for refraction).
    pub extra_full_screen_passes: u32,
    /// Extra geometry passes (e.g. a stencil-mask silhouette write).
    pub extra_geometry_passes: u32,
    /// Sampled-texture fetches per fragment (scene grab / terrain / noise).
    pub texture_samples_per_fragment: u32,
    /// Screen-area overdraw multiple relative to the entity silhouette.
    pub overdraw_factor: f32,
    /// Per-frame heap allocations. The contract is 0 for every effect.
    pub per_frame_heap_allocations: u32,
    /// Estimated GPU cost of one active instance at 1080p on the min-spec tier.
    pub est_min_spec_cost_us: f32,
}

impl ConcealmentCost {
    /// True iff this effect honors the zero-per-frame-allocation contract.
    pub fn is_alloc_free(self) -> bool {
        self.per_frame_heap_allocations == 0
    }
}

/// The costed design profile for a concealment state.
pub fn cost_for(state: ConcealmentVfxState) -> ConcealmentCost {
    match state.pass() {
        ConcealmentPass::ForwardMaterialOverride => ConcealmentCost {
            extra_full_screen_passes: 0,
            extra_geometry_passes: 0,
            texture_samples_per_fragment: 1,
            overdraw_factor: 1.0,
            per_frame_heap_allocations: 0,
            est_min_spec_cost_us: 30.0,
        },
        ConcealmentPass::ScreenSpaceRefraction => ConcealmentCost {
            // One grab-pass copy, amortized across all refracting entities.
            extra_full_screen_passes: 1,
            extra_geometry_passes: 0,
            texture_samples_per_fragment: 3,
            overdraw_factor: 1.0,
            per_frame_heap_allocations: 0,
            est_min_spec_cost_us: 120.0,
        },
        ConcealmentPass::StencilOutline => ConcealmentCost {
            extra_full_screen_passes: 0,
            // A stencil-mask write pass over the silhouette, then a re-draw.
            extra_geometry_passes: 1,
            texture_samples_per_fragment: 0,
            overdraw_factor: 1.4,
            per_frame_heap_allocations: 0,
            est_min_spec_cost_us: 90.0,
        },
        ConcealmentPass::VolumetricBillboard => ConcealmentCost {
            extra_full_screen_passes: 0,
            extra_geometry_passes: 0,
            texture_samples_per_fragment: 2,
            // Soft billboard shell; bounded to the billboard footprint.
            overdraw_factor: 2.5,
            per_frame_heap_allocations: 0,
            est_min_spec_cost_us: 80.0,
        },
        ConcealmentPass::TransitionDissolve => ConcealmentCost {
            extra_full_screen_passes: 0,
            extra_geometry_passes: 0,
            texture_samples_per_fragment: 1,
            overdraw_factor: 1.0,
            per_frame_heap_allocations: 0,
            est_min_spec_cost_us: 40.0,
        },
        ConcealmentPass::DecalTrail => ConcealmentCost {
            extra_full_screen_passes: 0,
            extra_geometry_passes: 0,
            texture_samples_per_fragment: 1,
            // Flat ground decals; shallow overdraw where trails overlap.
            overdraw_factor: 1.2,
            per_frame_heap_allocations: 0,
            est_min_spec_cost_us: 25.0,
        },
    }
}
