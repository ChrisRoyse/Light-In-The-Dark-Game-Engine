//! The per-entity concealment visual-state vocabulary (issue #1627).
//!
//! Each [`ConcealmentVfxState`] names one renderer-side concealment effect from
//! the stealth epic (#1597) and maps it to a WGSL fragment entry point and a
//! render technique ([`ConcealmentPass`]). These types are pure data: gameplay
//! systems (#1599 state model, #1615 invis, #1616 duo-dimension, #1619 faerie
//! fire/fog) select a state + parameter block; this module owns only how that
//! selection is rendered.

use serde::{Deserialize, Serialize};

/// One concealment/detection visual state a renderer can present per entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ConcealmentVfxState {
    /// Ghillie-style material cross-fade into local terrain albedo/normal.
    CamouflageBlend,
    /// Refraction/heat-haze grab-pass for detect-invis observers (#1615).
    DetectedShimmer,
    /// The transmuter 2D plane shift: paper-thin flatten + seam line (#1616).
    DuoDimensionFlatten,
    /// Persistent rim outline visible through occluders via a stencil pass (#1619).
    FaerieFireOutline,
    /// Rolling volumetric reveal burst centered on the caster (#1619).
    FaerieFogBurst,
    /// Druid model-swap to a biome tree with a grow-in/out dissolve.
    TreeformSwap,
    /// Smoke/dust/blindness vision-denial cloud volume (#1621/#1613).
    DenialVolume,
    /// Materialize/de-materialize sweep on invis apply/break (#1615).
    MaterializeTransition,
    /// Hide crouch-into-shadow darkening toward ambient cover.
    ShadowCrouchDarken,
    /// Track-mode trail decals: footprints, bent grass, age tinting (#1620).
    TrackTrail,
}

/// The render technique a concealment state is drawn with. Drives pass ordering
/// and pipeline state (blend, depth/stencil) in the eventual hot-path wiring and
/// is the axis the min-spec cost model ([`super::ConcealmentCost`]) keys on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ConcealmentPass {
    /// In-place forward material override; one draw, opaque/alpha, no extra pass.
    ForwardMaterialOverride,
    /// Grab-pass screen-space refraction sampling the captured background.
    ScreenSpaceRefraction,
    /// Stencil-masked silhouette re-draw that renders through occluders.
    StencilOutline,
    /// Camera-facing soft billboard shell approximating a volume (no raymarch).
    VolumetricBillboard,
    /// Dissolve-driven grow/materialize transition over a model swap.
    TransitionDissolve,
    /// Ground decal quads projected onto terrain.
    DecalTrail,
}

impl ConcealmentPass {
    pub fn id(self) -> &'static str {
        match self {
            Self::ForwardMaterialOverride => "forward_material_override",
            Self::ScreenSpaceRefraction => "screen_space_refraction",
            Self::StencilOutline => "stencil_outline",
            Self::VolumetricBillboard => "volumetric_billboard",
            Self::TransitionDissolve => "transition_dissolve",
            Self::DecalTrail => "decal_trail",
        }
    }
}

/// Every concealment VFX state, in a stable order. Used to build the library and
/// the FSV gallery (one entity per state).
pub const CONCEALMENT_VFX_STATES: [ConcealmentVfxState; 10] = [
    ConcealmentVfxState::CamouflageBlend,
    ConcealmentVfxState::DetectedShimmer,
    ConcealmentVfxState::DuoDimensionFlatten,
    ConcealmentVfxState::FaerieFireOutline,
    ConcealmentVfxState::FaerieFogBurst,
    ConcealmentVfxState::TreeformSwap,
    ConcealmentVfxState::DenialVolume,
    ConcealmentVfxState::MaterializeTransition,
    ConcealmentVfxState::ShadowCrouchDarken,
    ConcealmentVfxState::TrackTrail,
];

impl ConcealmentVfxState {
    /// Stable snake_case identifier (persisted, used as the shader-plan id suffix).
    pub fn id(self) -> &'static str {
        match self {
            Self::CamouflageBlend => "camouflage_blend",
            Self::DetectedShimmer => "detected_shimmer",
            Self::DuoDimensionFlatten => "duo_dimension_flatten",
            Self::FaerieFireOutline => "faerie_fire_outline",
            Self::FaerieFogBurst => "faerie_fog_burst",
            Self::TreeformSwap => "treeform_swap",
            Self::DenialVolume => "denial_volume",
            Self::MaterializeTransition => "materialize_transition",
            Self::ShadowCrouchDarken => "shadow_crouch_darken",
            Self::TrackTrail => "track_trail",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::CamouflageBlend => "Camouflage Blend",
            Self::DetectedShimmer => "Detected Shimmer",
            Self::DuoDimensionFlatten => "Duo-Dimension Flatten",
            Self::FaerieFireOutline => "Faerie Fire Outline",
            Self::FaerieFogBurst => "Faerie Fog Burst",
            Self::TreeformSwap => "Treeform Swap",
            Self::DenialVolume => "Denial Volume",
            Self::MaterializeTransition => "Materialize Transition",
            Self::ShadowCrouchDarken => "Shadow Crouch Darken",
            Self::TrackTrail => "Track Trail",
        }
    }

    /// WGSL fragment entry point in `concealment_effects.wgsl`.
    pub fn fragment_entry(self) -> &'static str {
        match self {
            Self::CamouflageBlend => "litd_conceal_camouflage_fs",
            Self::DetectedShimmer => "litd_conceal_shimmer_fs",
            Self::DuoDimensionFlatten => "litd_conceal_duodimension_fs",
            Self::FaerieFireOutline => "litd_conceal_faerie_fire_fs",
            Self::FaerieFogBurst => "litd_conceal_faerie_fog_fs",
            Self::TreeformSwap => "litd_conceal_treeform_fs",
            Self::DenialVolume => "litd_conceal_denial_fs",
            Self::MaterializeTransition => "litd_conceal_materialize_fs",
            Self::ShadowCrouchDarken => "litd_conceal_shadow_crouch_fs",
            Self::TrackTrail => "litd_conceal_track_trail_fs",
        }
    }

    /// The render technique this state is drawn with.
    pub fn pass(self) -> ConcealmentPass {
        match self {
            Self::CamouflageBlend
            | Self::DuoDimensionFlatten
            | Self::ShadowCrouchDarken => ConcealmentPass::ForwardMaterialOverride,
            Self::DetectedShimmer => ConcealmentPass::ScreenSpaceRefraction,
            Self::FaerieFireOutline => ConcealmentPass::StencilOutline,
            Self::FaerieFogBurst | Self::DenialVolume => ConcealmentPass::VolumetricBillboard,
            Self::TreeformSwap | Self::MaterializeTransition => {
                ConcealmentPass::TransitionDissolve
            }
            Self::TrackTrail => ConcealmentPass::DecalTrail,
        }
    }

    /// Parse a persisted id back to a state (loud `None` on unknown ids).
    pub fn from_id(id: &str) -> Option<Self> {
        CONCEALMENT_VFX_STATES
            .iter()
            .copied()
            .find(|state| state.id() == id)
    }
}
