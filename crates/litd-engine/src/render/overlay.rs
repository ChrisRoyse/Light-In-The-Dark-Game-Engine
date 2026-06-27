use bytemuck::{Pod, Zeroable};

use crate::{EngineError, math::Vec2};

const MAX_OVERLAY_RECTS: usize = 4096;
const VERTICES_PER_RECT: usize = 6;
const MAX_OVERLAY_VERTICES: usize = MAX_OVERLAY_RECTS * VERTICES_PER_RECT;

const OVERLAY_WGSL: &str = r#"
struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn litd_overlay_vs(
    @location(0) position: vec2<f32>,
    @location(1) color: vec4<f32>,
) -> VertexOut {
    var out: VertexOut;
    out.position = vec4<f32>(position, 0.0, 1.0);
    out.color = color;
    return out;
}

@fragment
fn litd_overlay_fs(in: VertexOut) -> @location(0) vec4<f32> {
    return in.color;
}
"#;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayRect {
    pub min_px: Vec2,
    pub max_px: Vec2,
    pub color: [f32; 4],
}

impl OverlayRect {
    pub fn new(min_px: Vec2, max_px: Vec2, color: [f32; 4]) -> Result<Self, EngineError> {
        let rect = Self {
            min_px,
            max_px,
            color,
        };
        rect.validate()?;
        Ok(rect)
    }

    fn validate(&self) -> Result<(), EngineError> {
        if !self.min_px.is_finite()
            || !self.max_px.is_finite()
            || self.min_px.x >= self.max_px.x
            || self.min_px.y >= self.max_px.y
            || self.color.iter().any(|value| !value.is_finite())
            || self.color.iter().any(|value| *value < 0.0 || *value > 1.0)
        {
            return Err(EngineError::UiRenderInvalidConfig {
                field: "render.overlay.rect".to_string(),
                reason: "overlay rect coordinates and color must be finite and valid".to_string(),
            });
        }
        Ok(())
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct OverlayVertex {
    position: [f32; 2],
    color: [f32; 4],
}

const ZERO_VERTEX: OverlayVertex = OverlayVertex {
    position: [0.0, 0.0],
    color: [0.0, 0.0, 0.0, 0.0],
};

pub struct OverlayResources {
    pipeline: wgpu::RenderPipeline,
    vertex_buffer: wgpu::Buffer,
    vertex_capacity: usize,
}

impl OverlayResources {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("litd-overlay-shader"),
            source: wgpu::ShaderSource::Wgsl(OVERLAY_WGSL.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("litd-overlay-pipeline-layout"),
            bind_group_layouts: &[],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("litd-overlay-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("litd_overlay_vs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<OverlayVertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: std::mem::size_of::<[f32; 2]>() as wgpu::BufferAddress,
                            shader_location: 1,
                        },
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("litd_overlay_fs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("litd-overlay-vertex-buffer"),
            size: (MAX_OVERLAY_VERTICES * std::mem::size_of::<OverlayVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            vertex_buffer,
            vertex_capacity: MAX_OVERLAY_VERTICES,
        }
    }

    pub fn draw<'a>(
        &'a self,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'a>,
        width: u32,
        height: u32,
        rects: &[OverlayRect],
    ) -> Result<(), EngineError> {
        if rects.is_empty() {
            return Ok(());
        }
        if rects.len() > MAX_OVERLAY_RECTS {
            return Err(EngineError::UiRenderInvalidConfig {
                field: "render.overlay.rect_count".to_string(),
                reason: format!(
                    "{} overlay rects exceeds {}",
                    rects.len(),
                    MAX_OVERLAY_RECTS
                ),
            });
        }
        let mut vertices = [ZERO_VERTEX; MAX_OVERLAY_VERTICES];
        let mut vertex_count = 0;
        for rect in rects {
            rect.validate()?;
            push_rect_vertices(&mut vertices, &mut vertex_count, *rect, width, height);
        }
        if vertex_count > self.vertex_capacity {
            return Err(EngineError::UiRenderInvalidConfig {
                field: "render.overlay.vertices".to_string(),
                reason: "overlay vertex capacity exceeded".to_string(),
            });
        }
        queue.write_buffer(
            &self.vertex_buffer,
            0,
            bytemuck::cast_slice(&vertices[..vertex_count]),
        );
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.draw(0..vertex_count as u32, 0..1);
        Ok(())
    }
}

fn push_rect_vertices(
    out: &mut [OverlayVertex; MAX_OVERLAY_VERTICES],
    vertex_count: &mut usize,
    rect: OverlayRect,
    width: u32,
    height: u32,
) {
    let min = pixel_to_ndc(rect.min_px, width, height);
    let max = pixel_to_ndc(rect.max_px, width, height);
    let color = rect.color;
    let vertices = [
        vertex(min.x, min.y, color),
        vertex(max.x, min.y, color),
        vertex(max.x, max.y, color),
        vertex(min.x, min.y, color),
        vertex(max.x, max.y, color),
        vertex(min.x, max.y, color),
    ];
    out[*vertex_count..*vertex_count + VERTICES_PER_RECT].copy_from_slice(&vertices);
    *vertex_count += VERTICES_PER_RECT;
}

fn pixel_to_ndc(position: Vec2, width: u32, height: u32) -> Vec2 {
    Vec2::new(
        position.x / width as f32 * 2.0 - 1.0,
        1.0 - position.y / height as f32 * 2.0,
    )
}

fn vertex(x: f32, y: f32, color: [f32; 4]) -> OverlayVertex {
    OverlayVertex {
        position: [x, y],
        color,
    }
}
