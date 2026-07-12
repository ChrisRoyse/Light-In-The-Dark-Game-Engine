//! Real-device wgpu render + readback for the concealment VFX gallery (#1627).
//!
//! Draws one concealment fragment entry per horizontal stripe of an offscreen
//! RGBA8 target (scissor-clipped full-screen quad), then copies the target back
//! to CPU. Every state shares one WGSL module and one pipeline layout; only the
//! fragment entry point + the per-effect params uniform differ, so this proves
//! each effect produces distinct real pixels.

use std::sync::mpsc;

use wgpu::util::DeviceExt;

use crate::{EngineError, gpu::GpuContext};

use super::{CONCEALMENT_EFFECTS_WGSL, ConcealmentCameraGpu, ConcealmentStatePass};

const NOISE_SIZE: u32 = 128;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ConcealVertex {
    position: [f32; 3],
    uv: [f32; 2],
    normal: [f32; 3],
}

pub(super) struct ConcealmentGpuReadback {
    pub pixels: Vec<[u8; 4]>,
    pub row_pitch: u32,
    pub readback_bytes: usize,
    pub executed_fragment_entries: Vec<String>,
}

struct ConcealLayouts {
    camera: wgpu::BindGroupLayout,
    texture: wgpu::BindGroupLayout,
    params: wgpu::BindGroupLayout,
}

pub(super) fn render_state_stripes(
    context: &GpuContext,
    width: u32,
    height: u32,
    camera: &ConcealmentCameraGpu,
    passes: &[ConcealmentStatePass],
) -> Result<ConcealmentGpuReadback, EngineError> {
    let device = context.device();
    let queue = context.queue();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let target = target_texture(device, width, height, format);
    let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let layouts = bind_group_layouts(device);
    let pipeline_layout = pipeline_layout(device, &layouts);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("litd-concealment-effects-shader"),
        source: wgpu::ShaderSource::Wgsl(CONCEALMENT_EFFECTS_WGSL.into()),
    });
    let camera_buf = uniform_buffer(device, camera, "litd-conceal-camera");
    let camera_bind = buffer_bind_group(
        device,
        &layouts.camera,
        &camera_buf,
        "litd-conceal-camera-bind",
    );
    let (noise_texture, sampler) = noise_texture(device, queue);
    let noise_view = noise_texture.create_view(&wgpu::TextureViewDescriptor::default());
    let noise_bind = noise_bind_group(device, &layouts.texture, &noise_view, &sampler);
    let vertices = vertex_buffer(device);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("litd-concealment-gpu-encoder"),
    });
    let mut executed = Vec::with_capacity(passes.len());
    for (index, pass) in passes.iter().enumerate() {
        let pipeline = render_pipeline(
            device,
            &shader,
            &pipeline_layout,
            format,
            pass.fragment_entry,
        );
        let params = uniform_buffer(device, &pass.params, "litd-conceal-params");
        let params_bind =
            buffer_bind_group(device, &layouts.params, &params, "litd-conceal-params-bind");
        let [rx, ry, rw, rh] = pass.region;
        {
            let mut render = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("litd-concealment-stripe-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: if index == 0 {
                            // Transparent black: with alpha blending the target
                            // alpha then reflects each effect's real coverage, so
                            // readback can distinguish opaque overrides from
                            // partial-coverage volumetrics and edge-on slivers.
                            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            render.set_viewport(rx as f32, ry as f32, rw as f32, rh as f32, 0.0, 1.0);
            render.set_scissor_rect(rx, ry, rw, rh);
            render.set_pipeline(&pipeline);
            render.set_bind_group(0, &camera_bind, &[]);
            render.set_bind_group(1, &noise_bind, &[]);
            render.set_bind_group(2, &params_bind, &[]);
            render.set_vertex_buffer(0, vertices.slice(..));
            render.draw(0..6, 0..1);
        }
        executed.push(pass.fragment_entry.to_string());
    }
    let (readback, row_pitch, readback_bytes) =
        copy_target_to_readback(device, &mut encoder, &target, width, height);
    queue.submit([encoder.finish()]);
    let pixels = map_image_readback(device, &readback, width, height, row_pitch)?;
    Ok(ConcealmentGpuReadback {
        pixels,
        row_pitch,
        readback_bytes,
        executed_fragment_entries: executed,
    })
}

fn target_texture(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("litd-concealment-output"),
        size: extent(width, height),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn bind_group_layouts(device: &wgpu::Device) -> ConcealLayouts {
    ConcealLayouts {
        camera: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("litd-conceal-camera-layout"),
            entries: &[buffer_layout(
                0,
                wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            )],
        }),
        texture: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("litd-conceal-texture-layout"),
            entries: &[texture_layout(0), sampler_layout(1)],
        }),
        params: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("litd-conceal-params-layout"),
            entries: &[buffer_layout(0, wgpu::ShaderStages::FRAGMENT)],
        }),
    }
}

fn pipeline_layout(device: &wgpu::Device, layouts: &ConcealLayouts) -> wgpu::PipelineLayout {
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("litd-conceal-pipeline-layout"),
        bind_group_layouts: &[&layouts.camera, &layouts.texture, &layouts.params],
        push_constant_ranges: &[],
    })
}

fn render_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    fragment_entry: &str,
) -> wgpu::RenderPipeline {
    const ATTRS: [wgpu::VertexAttribute; 3] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x3];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("litd-conceal-pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("litd_conceal_vs"),
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<ConcealVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &ATTRS,
            }],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment_entry),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

fn vertex_buffer(device: &wgpu::Device) -> wgpu::Buffer {
    // Full-screen NDC quad. Corner normals fan outward so the fresnel proxy
    // produces a real silhouette-style rim gradient (bright edges, dim center).
    let bl = vertex([-1.0, -1.0, 0.0], [0.0, 1.0], [-0.7, -0.7, 0.4]);
    let br = vertex([1.0, -1.0, 0.0], [1.0, 1.0], [0.7, -0.7, 0.4]);
    let tr = vertex([1.0, 1.0, 0.0], [1.0, 0.0], [0.7, 0.7, 0.4]);
    let tl = vertex([-1.0, 1.0, 0.0], [0.0, 0.0], [-0.7, 0.7, 0.4]);
    let vertices = [bl, br, tr, bl, tr, tl];
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("litd-conceal-quad-vertices"),
        contents: bytemuck::cast_slice(&vertices),
        usage: wgpu::BufferUsages::VERTEX,
    })
}

fn vertex(position: [f32; 3], uv: [f32; 2], normal: [f32; 3]) -> ConcealVertex {
    ConcealVertex {
        position,
        uv,
        normal,
    }
}

fn uniform_buffer<T: bytemuck::Pod>(
    device: &wgpu::Device,
    value: &T,
    label: &'static str,
) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: bytemuck::bytes_of(value),
        usage: wgpu::BufferUsages::UNIFORM,
    })
}

fn noise_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> (wgpu::Texture, wgpu::Sampler) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("litd-conceal-noise"),
        size: extent(NOISE_SIZE, NOISE_SIZE),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        &noise_bytes(),
        copy_layout(NOISE_SIZE),
        extent(NOISE_SIZE, NOISE_SIZE),
    );
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("litd-conceal-noise-sampler"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..wgpu::SamplerDescriptor::default()
    });
    (texture, sampler)
}

// A tiling texture that doubles as terrain albedo (green-biased rgb) and a
// noise atlas (varied red channel) for the dissolve / cloud effects.
fn noise_bytes() -> Vec<u8> {
    let row_pitch = align_to(NOISE_SIZE * 4, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) as usize;
    let mut bytes = Vec::with_capacity(row_pitch * NOISE_SIZE as usize);
    for y in 0..NOISE_SIZE {
        for x in 0..NOISE_SIZE {
            let nx = x as f32 / (NOISE_SIZE - 1) as f32;
            let ny = y as f32 / (NOISE_SIZE - 1) as f32;
            let noise = ((nx * 17.0).sin() * (ny * 13.0).cos() * 0.5 + 0.5).clamp(0.0, 1.0);
            let mottle = ((nx * 6.0 + ny * 4.0).sin() * 0.5 + 0.5) * 0.5;
            let r = (noise * 255.0).round() as u8;
            let g = ((0.35 + mottle * 0.4).clamp(0.0, 1.0) * 255.0).round() as u8;
            let b = ((0.2 + noise * 0.2).clamp(0.0, 1.0) * 255.0).round() as u8;
            bytes.extend_from_slice(&[r, g, b, 255]);
        }
        bytes.extend(std::iter::repeat_n(
            0,
            row_pitch - (NOISE_SIZE * 4) as usize,
        ));
    }
    bytes
}

fn buffer_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
    label: &'static str,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    })
}

fn noise_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("litd-conceal-noise-bind"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

fn buffer_layout(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn texture_layout(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_layout(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

fn copy_target_to_readback(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
) -> (wgpu::Buffer, u32, usize) {
    let row_pitch = align_to(width * 4, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let size = row_pitch as u64 * height as u64;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("litd-conceal-output-readback"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row_pitch),
                rows_per_image: Some(height),
            },
        },
        extent(width, height),
    );
    (readback, row_pitch, size as usize)
}

fn map_image_readback(
    device: &wgpu::Device,
    readback: &wgpu::Buffer,
    width: u32,
    height: u32,
    row_pitch: u32,
) -> Result<Vec<[u8; 4]>, EngineError> {
    let slice = readback.slice(..);
    let (tx, rx) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|error| {
            gpu_error(
                "render_gpu.map.poll",
                format!("device poll failed: {error}"),
            )
        })?;
    rx.recv()
        .map_err(|error| {
            gpu_error(
                "render_gpu.map.recv",
                format!("map callback failed: {error}"),
            )
        })?
        .map_err(|error| gpu_error("render_gpu.map", format!("buffer map failed: {error:?}")))?;
    let mapped = slice.get_mapped_range();
    let bytes = mapped.to_vec();
    drop(mapped);
    readback.unmap();
    let row_bytes = width as usize * 4;
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for row in bytes.chunks(row_pitch as usize).take(height as usize) {
        let source = row.get(..row_bytes).ok_or_else(|| {
            gpu_error(
                "render_gpu.image.layout",
                "mapped row shorter than RGBA8 width".to_string(),
            )
        })?;
        pixels.extend(
            source
                .chunks_exact(4)
                .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]]),
        );
    }
    let expected = (width * height) as usize;
    if pixels.len() != expected {
        return Err(gpu_error(
            "render_gpu.image.pixels",
            format!("expected {expected} pixels, read {}", pixels.len()),
        ));
    }
    Ok(pixels)
}

fn extent(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

fn copy_layout(width: u32) -> wgpu::TexelCopyBufferLayout {
    wgpu::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(align_to(width * 4, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)),
        rows_per_image: None,
    }
}

fn align_to(value: u32, alignment: u32) -> u32 {
    value.div_ceil(alignment) * alignment
}

fn gpu_error(field: &str, reason: String) -> EngineError {
    EngineError::ConcealmentVfxInvalidConfig {
        state: "gpu".to_string(),
        field: field.to_string(),
        reason,
    }
}
