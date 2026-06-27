//! Editor world viewport renderer: real wgpu mesh/depth/fog pass for the
//! center editor viewport. Egui may compose chrome after this pass, but it does
//! not paint the world.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::{
    EngineError,
    math::{Mat4, Vec3},
};

#[path = "editor_world_scene.rs"]
mod editor_world_scene;

use editor_world_scene::build_reference_scene;
pub use editor_world_scene::{EditorWorldSceneBuffers, EditorWorldSceneMetadata};

pub const EDITOR_WORLD_WGSL: &str = include_str!("editor_world.wgsl");
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 3] = [
    wgpu::VertexAttribute {
        offset: 0,
        shader_location: 0,
        format: wgpu::VertexFormat::Float32x3,
    },
    wgpu::VertexAttribute {
        offset: 12,
        shader_location: 1,
        format: wgpu::VertexFormat::Float32x3,
    },
    wgpu::VertexAttribute {
        offset: 24,
        shader_location: 2,
        format: wgpu::VertexFormat::Float32x4,
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditorViewportRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl EditorViewportRect {
    pub fn from_float_bounds(
        min_x: f32,
        min_y: f32,
        max_x: f32,
        max_y: f32,
        surface_width: u32,
        surface_height: u32,
    ) -> Result<Self, EngineError> {
        if !min_x.is_finite() || !min_y.is_finite() || !max_x.is_finite() || !max_y.is_finite() {
            return world_error("viewport_rect", "bounds must be finite");
        }
        if min_x < 0.0 || min_y < 0.0 || max_x <= min_x || max_y <= min_y {
            return world_error("viewport_rect", "bounds must be positive and ordered");
        }
        let x = min_x.floor() as u32;
        let y = min_y.floor() as u32;
        let right = max_x.ceil() as u32;
        let bottom = max_y.ceil() as u32;
        if right > surface_width || bottom > surface_height {
            return world_error(
                "viewport_rect",
                format!(
                    "rect {x},{y}->{right},{bottom} exceeds surface {surface_width}x{surface_height}"
                ),
            );
        }
        Self::new(x, y, right - x, bottom - y)
    }

    pub fn new(x: u32, y: u32, width: u32, height: u32) -> Result<Self, EngineError> {
        if width == 0 || height == 0 {
            return world_error("viewport_rect", "width and height must be non-zero");
        }
        Ok(Self {
            x,
            y,
            width,
            height,
        })
    }

    pub fn aspect_ratio(self) -> f32 {
        self.width as f32 / self.height as f32
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EditorWorldCameraState {
    pub target_world: Vec3,
    pub distance: f32,
    pub yaw_degrees: f32,
    pub pitch_degrees: f32,
}

impl EditorWorldCameraState {
    pub fn validate(self) -> Result<(), EngineError> {
        if !self.target_world.is_finite()
            || !self.distance.is_finite()
            || !self.yaw_degrees.is_finite()
            || !self.pitch_degrees.is_finite()
            || self.distance <= 0.0
            || self.pitch_degrees >= 0.0
            || self.pitch_degrees < -89.0
        {
            return world_error(
                "camera",
                "target, distance, yaw, and negative bird-eye pitch must be finite and valid",
            );
        }
        Ok(())
    }

    fn eye(self) -> Vec3 {
        let yaw = self.yaw_degrees.to_radians();
        let pitch = self.pitch_degrees.to_radians();
        let horizontal = self.distance * pitch.cos();
        self.target_world
            + Vec3::new(
                horizontal * yaw.sin(),
                -self.distance * pitch.sin(),
                horizontal * yaw.cos(),
            )
    }

    fn view_projection(self, aspect_ratio: f32) -> Mat4 {
        let view = Mat4::look_at_rh(self.eye(), self.target_world, Vec3::Y);
        let projection = Mat4::perspective_rh(55.0_f32.to_radians(), aspect_ratio, 0.1, 900.0);
        projection * view
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditorWorldSceneMetrics {
    pub vertex_count: u32,
    pub index_count: u32,
    pub triangle_count: u32,
    pub mesh_primitives: u32,
}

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
    pub shader_label: &'static str,
    pub depth_format: &'static str,
    pub viewport_rect: String,
    pub vertex_count: u32,
    pub index_count: u32,
    pub triangle_count: u32,
    pub mesh_primitives: u32,
    pub draw_calls: u32,
}

pub struct EditorWorldRenderer {
    pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    scene: EditorWorldSceneMetrics,
    scene_metadata: EditorWorldSceneMetadata,
    depth: DepthTarget,
}

impl EditorWorldRenderer {
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        surface_width: u32,
        surface_height: u32,
    ) -> Result<Self, EngineError> {
        if surface_width == 0 || surface_height == 0 {
            return world_error("surface", "surface size must be non-zero");
        }
        Self::new_with_scene(
            device,
            surface_format,
            surface_width,
            surface_height,
            build_reference_scene(),
        )
    }

    pub fn new_with_scene(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        surface_width: u32,
        surface_height: u32,
        scene_buffers: EditorWorldSceneBuffers,
    ) -> Result<Self, EngineError> {
        if surface_width == 0 || surface_height == 0 {
            return world_error("surface", "surface size must be non-zero");
        }
        let scene = scene_buffers.metrics()?;
        let scene_metadata = scene_buffers.metadata();
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("litd-editor-world-uniform"),
            size: std::mem::size_of::<EditorWorldUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group_layout = bind_group_layout(device);
        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("litd-editor-world-bind-group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });
        let pipeline = pipeline(device, &bind_group_layout, surface_format);
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("litd-editor-world-vertices"),
            contents: bytemuck::cast_slice(&scene_buffers.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("litd-editor-world-indices"),
            contents: bytemuck::cast_slice(&scene_buffers.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Ok(Self {
            pipeline,
            uniform_buffer,
            uniform_bind_group,
            vertex_buffer,
            index_buffer,
            scene,
            scene_metadata,
            depth: DepthTarget::new(device, surface_width, surface_height),
        })
    }

    pub fn prepare_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        surface_width: u32,
        surface_height: u32,
        viewport: EditorViewportRect,
        camera: EditorWorldCameraState,
    ) -> Result<EditorWorldRenderEvidence, EngineError> {
        camera.validate()?;
        if viewport.x + viewport.width > surface_width
            || viewport.y + viewport.height > surface_height
        {
            return world_error("viewport_rect", "viewport exceeds current surface size");
        }
        self.depth
            .resize_if_needed(device, surface_width, surface_height);
        let uniform = EditorWorldUniform::new(camera, viewport.aspect_ratio());
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
        Ok(self.evidence(viewport))
    }

    pub fn depth_attachment(&self) -> wgpu::RenderPassDepthStencilAttachment<'_> {
        wgpu::RenderPassDepthStencilAttachment {
            view: &self.depth.view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, viewport: EditorViewportRect) {
        pass.set_viewport(
            viewport.x as f32,
            viewport.y as f32,
            viewport.width as f32,
            viewport.height as f32,
            0.0,
            1.0,
        );
        pass.set_scissor_rect(viewport.x, viewport.y, viewport.width, viewport.height);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.uniform_bind_group, &[]);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.scene.index_count, 0, 0..1);
    }

    pub fn scene_metrics(&self) -> EditorWorldSceneMetrics {
        self.scene
    }

    fn evidence(&self, viewport: EditorViewportRect) -> EditorWorldRenderEvidence {
        EditorWorldRenderEvidence {
            renderer_kind: "litd_engine_wgpu_editor_world_view",
            scene_name: self.scene_metadata.scene_name.clone(),
            scene_source_id: self.scene_metadata.source_id.clone(),
            scene_source_path: self.scene_metadata.source_path.clone(),
            scene_dependency_count: self.scene_metadata.dependency_count,
            scene_material_count: self.scene_metadata.material_count,
            scene_texture_count: self.scene_metadata.texture_count,
            scene_image_count: self.scene_metadata.image_count,
            shader_label: "litd-editor-world-shader",
            depth_format: "Depth32Float",
            viewport_rect: format!(
                "{},{}->{},{}",
                viewport.x,
                viewport.y,
                viewport.x + viewport.width,
                viewport.y + viewport.height
            ),
            vertex_count: self.scene.vertex_count,
            index_count: self.scene.index_count,
            triangle_count: self.scene.triangle_count,
            mesh_primitives: self.scene.mesh_primitives,
            draw_calls: 1,
        }
    }
}

pub fn reference_editor_world_scene_metrics() -> Result<EditorWorldSceneMetrics, EngineError> {
    build_reference_scene().metrics()
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct EditorWorldUniform {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    light_dir: [f32; 4],
    fog_color: [f32; 4],
    params: [f32; 4],
}

impl EditorWorldUniform {
    fn new(camera: EditorWorldCameraState, aspect_ratio: f32) -> Self {
        Self {
            view_proj: camera.view_projection(aspect_ratio).to_cols_array_2d(),
            camera_pos: camera.eye().extend(1.0).to_array(),
            light_dir: Vec3::new(-0.45, -0.72, -0.32)
                .normalize()
                .extend(0.0)
                .to_array(),
            fog_color: [0.27, 0.38, 0.48, 1.0],
            params: [105.0, 320.0, 0.74, 1.18],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct EditorWorldVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color_emissive: [f32; 4],
}

impl EditorWorldVertex {
    pub fn new(position: [f32; 3], normal: [f32; 3], color_emissive: [f32; 4]) -> Self {
        Self {
            position,
            normal,
            color_emissive,
        }
    }
}

struct DepthTarget {
    view: wgpu::TextureView,
    width: u32,
    height: u32,
}

impl DepthTarget {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("litd-editor-world-depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        Self {
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            width,
            height,
        }
    }

    fn resize_if_needed(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        if self.width != width || self.height != height {
            *self = Self::new(device, width, height);
        }
    }
}

fn bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("litd-editor-world-bind-layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    })
}

fn pipeline(
    device: &wgpu::Device,
    bind_group_layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("litd-editor-world-shader"),
        source: wgpu::ShaderSource::Wgsl(EDITOR_WORLD_WGSL.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("litd-editor-world-pipeline-layout"),
        bind_group_layouts: &[bind_group_layout],
        push_constant_ranges: &[],
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("litd-editor-world-pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("litd_editor_world_vs"),
            buffers: &[vertex_layout()],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("litd_editor_world_fs"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

fn vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<EditorWorldVertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &VERTEX_ATTRIBUTES,
    }
}

fn world_error<T>(field: impl Into<String>, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(EngineError::EditorWorldRendererInvalidConfig {
        field: field.into(),
        reason: reason.into(),
    })
}

#[cfg(test)]
#[path = "editor_world_tests.rs"]
mod tests;
