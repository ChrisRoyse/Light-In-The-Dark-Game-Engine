//! Skeletal animation loading, sampling, and GPU joint-palette upload support.

#[path = "animation/gltf_loader.rs"]
mod gltf_loader;
#[path = "animation/gpu.rs"]
mod gpu;
#[path = "animation/morph.rs"]
mod morph;
#[path = "animation/morph_gpu.rs"]
mod morph_gpu;
#[path = "animation/morph_types.rs"]
mod morph_types;
#[path = "animation/sample.rs"]
mod sample;
#[path = "animation/types.rs"]
mod types;

pub use gltf_loader::load_gltf_skeletal_animation_asset;
pub use gpu::{
    GpuJointMatrix, SKINNING_PALETTE_BIND_GROUP, SKINNING_PALETTE_BINDING, SKINNING_SHADER_ID,
    SkinningPaletteUpload, SkinningVertexInfluences, build_skinning_palette_upload,
    create_skinning_palette_buffer,
};
pub use morph::{load_gltf_morph_target_animation_asset, sample_morph_target_weights};
pub use morph_gpu::{
    MORPH_DELTA_BINDING, MORPH_SHADER_ID, MORPH_WEIGHT_BIND_GROUP, MORPH_WEIGHT_BINDING,
    MorphWeightUpload, build_morph_weight_upload, create_morph_weight_buffer,
};
pub use morph_types::{
    MorphMesh, MorphPrimitiveSummary, MorphSampleRequest, MorphTargetAnimationAsset,
    MorphWeightChannel, MorphWeightClip, MorphWeightSample,
};
pub use sample::sample_skeletal_animation;
pub use types::{
    AnimationChannel, AnimationChannelValues, AnimationClip, AnimationInterpolation, AnimationNode,
    AnimationPose, AnimationProperty, AnimationSampleRequest, AnimationSkin, MAX_SKINNING_JOINTS,
    SkeletalAnimationAsset,
};

pub(crate) fn invalid_animation<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, crate::EngineError> {
    Err(crate::EngineError::AnimationInvalidConfig {
        field: format!("animation.{}", field.into()),
        reason: reason.into(),
    })
}

#[cfg(test)]
#[path = "animation/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "animation/morph_tests.rs"]
mod morph_tests;
