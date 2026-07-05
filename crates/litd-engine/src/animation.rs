//! Skeletal animation loading, sampling, and GPU joint-palette upload support.

#[path = "animation/gltf_loader.rs"]
mod gltf_loader;
#[path = "animation/gpu.rs"]
mod gpu;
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
