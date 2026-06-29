use bytemuck::{Pod, Zeroable};

use crate::math::Vec3;

use super::EditorWorldCameraState;

pub(super) const ATMOSPHERE_MODEL: &str = "exponential_squared_distance_plus_height_fog";
pub(super) const ATMOSPHERE_PROFILE: &str = "fog_color=0.035,0.055,0.078;distance_start=34;distance_range=190;fog_max=0.58;height_reference=20;height_range=92;height_strength=0.30;aerial_strength=0.32;light_power=1.08";

const FOG_COLOR: [f32; 4] = [0.035, 0.055, 0.078, 1.0];
const FOG_START: f32 = 34.0;
const FOG_RANGE: f32 = 190.0;
const FOG_MAX: f32 = 0.58;
const LIGHT_POWER: f32 = 1.08;
const HEIGHT_REFERENCE: f32 = 20.0;
const HEIGHT_RANGE: f32 = 92.0;
const HEIGHT_STRENGTH: f32 = 0.30;
const AERIAL_STRENGTH: f32 = 0.32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorWorldRenderEvidence {
    pub renderer_kind: &'static str,
    pub scene_name: String,
    pub scene_source_id: String,
    pub scene_source_path: String,
    pub scene_dependency_count: u32,
    pub scene_material_count: u32,
    pub scene_texture_count: u32,
    pub scene_image_count: u32,
    pub scene_is_blank: bool,
    pub blank_grid_visible: bool,
    pub base_color_texture_source_path: String,
    pub base_color_texture_width: u32,
    pub base_color_texture_height: u32,
    pub base_color_texture_bytes: u32,
    pub normal_texture_source_path: String,
    pub normal_texture_width: u32,
    pub normal_texture_height: u32,
    pub normal_texture_bytes: u32,
    pub metallic_roughness_texture_source_path: String,
    pub metallic_roughness_texture_width: u32,
    pub metallic_roughness_texture_height: u32,
    pub metallic_roughness_texture_bytes: u32,
    pub shader_label: &'static str,
    pub post_shader_label: &'static str,
    pub hdr_format: &'static str,
    pub additive_blend_mode: &'static str,
    pub atmosphere_model: &'static str,
    pub atmosphere_profile: &'static str,
    pub bloom_passes: u32,
    pub bloom_intensity: &'static str,
    pub exposure: &'static str,
    pub color_grade: &'static str,
    pub depth_format: &'static str,
    pub viewport_rect: String,
    pub vertex_count: u32,
    pub index_count: u32,
    pub triangle_count: u32,
    pub mesh_primitives: u32,
    pub draw_calls: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct EditorWorldUniform {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    light_dir: [f32; 4],
    fog_color: [f32; 4],
    params: [f32; 4],
    atmosphere: [f32; 4],
}

impl EditorWorldUniform {
    pub(super) fn new(camera: EditorWorldCameraState, aspect_ratio: f32) -> Self {
        Self {
            view_proj: camera.view_projection(aspect_ratio).to_cols_array_2d(),
            camera_pos: camera.eye().extend(1.0).to_array(),
            light_dir: Vec3::new(-0.45, -0.72, -0.32)
                .normalize()
                .extend(0.0)
                .to_array(),
            fog_color: FOG_COLOR,
            params: [FOG_START, FOG_RANGE, FOG_MAX, LIGHT_POWER],
            atmosphere: [
                HEIGHT_REFERENCE,
                HEIGHT_RANGE,
                HEIGHT_STRENGTH,
                AERIAL_STRENGTH,
            ],
        }
    }
}
