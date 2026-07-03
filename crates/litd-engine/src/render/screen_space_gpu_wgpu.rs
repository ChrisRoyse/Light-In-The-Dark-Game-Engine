use std::sync::mpsc;

use wgpu::util::DeviceExt;

use crate::EngineError;

use super::{SCREEN_SPACE_WGSL, ScreenSpacePassKind};
use super::{ScreenSpaceGpuInputImage, ScreenSpaceGpuUniform, screen_gpu_error};

pub(super) struct ScreenSpacePipelines {
    msaa_resolve: wgpu::RenderPipeline,
    ssao_gather: wgpu::RenderPipeline,
    ssao_blur: wgpu::RenderPipeline,
    motion_vectors: wgpu::RenderPipeline,
    stylized_ssr: wgpu::RenderPipeline,
    taa_resolve: wgpu::RenderPipeline,
    fxaa: wgpu::RenderPipeline,
}

pub(super) struct ScreenSpaceTextures {
    pub source: wgpu::Texture,
    pub history: wgpu::Texture,
    pub geometry: wgpu::Texture,
    pub ping: wgpu::Texture,
    pub pong: wgpu::Texture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TextureSlot {
    Source,
    Ping,
    Pong,
}

pub(super) fn upload_textures(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    input: &ScreenSpaceGpuInputImage,
) -> ScreenSpaceTextures {
    let source = input_texture(device, input.width, input.height, "litd-screen-source");
    let history = input_texture(device, input.width, input.height, "litd-screen-history");
    let geometry = input_texture(device, input.width, input.height, "litd-screen-geometry");
    queue.write_texture(
        source.as_image_copy(),
        &rgba_bytes(input.color_pixels(), input.width, input.height),
        copy_layout(input.width),
        extent(input.width, input.height),
    );
    queue.write_texture(
        history.as_image_copy(),
        &rgba_bytes(input.history_pixels(), input.width, input.height),
        copy_layout(input.width),
        extent(input.width, input.height),
    );
    queue.write_texture(
        geometry.as_image_copy(),
        &geometry_bytes(input),
        copy_layout(input.width),
        extent(input.width, input.height),
    );
    ScreenSpaceTextures {
        source,
        history,
        geometry,
        ping: target_texture(device, input.width, input.height, "litd-screen-ping"),
        pong: target_texture(device, input.width, input.height, "litd-screen-pong"),
    }
}

pub(super) fn bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("litd-screen-space-bind-layout"),
        entries: &[
            texture_layout(0),
            texture_layout(1),
            texture_layout(2),
            buffer_layout(3),
        ],
    })
}

pub(super) fn uniform_buffer(
    device: &wgpu::Device,
    uniform: &ScreenSpaceGpuUniform,
) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("litd-screen-space-uniform"),
        contents: bytemuck::bytes_of(uniform),
        usage: wgpu::BufferUsages::UNIFORM,
    })
}

pub(super) fn pipelines(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
) -> ScreenSpacePipelines {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("litd-screen-space-shader"),
        source: wgpu::ShaderSource::Wgsl(SCREEN_SPACE_WGSL.into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("litd-screen-space-pipeline-layout"),
        bind_group_layouts: &[layout],
        push_constant_ranges: &[],
    });
    let make = |fragment_entry, label| {
        pipeline(
            device,
            &shader,
            &pipeline_layout,
            format,
            fragment_entry,
            label,
        )
    };
    ScreenSpacePipelines {
        msaa_resolve: make(
            "litd_screen_msaa_resolve_fs",
            "litd-screen-msaa-resolve-pipeline",
        ),
        ssao_gather: make(
            "litd_screen_ssao_gather_fs",
            "litd-screen-ssao-gather-pipeline",
        ),
        ssao_blur: make("litd_screen_ssao_blur_fs", "litd-screen-ssao-blur-pipeline"),
        motion_vectors: make(
            "litd_screen_motion_vectors_fs",
            "litd-screen-motion-vectors-pipeline",
        ),
        stylized_ssr: make(
            "litd_screen_stylized_ssr_fs",
            "litd-screen-stylized-ssr-pipeline",
        ),
        taa_resolve: make(
            "litd_screen_taa_resolve_fs",
            "litd-screen-taa-resolve-pipeline",
        ),
        fxaa: make("litd_screen_fxaa_fs", "litd-screen-fxaa-pipeline"),
    }
}

pub(super) fn render_pass(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    layout: &wgpu::BindGroupLayout,
    pipelines: &ScreenSpacePipelines,
    textures: &ScreenSpaceTextures,
    uniform: &wgpu::Buffer,
    pass_kind: ScreenSpacePassKind,
    current: TextureSlot,
) -> TextureSlot {
    let target_slot = match current {
        TextureSlot::Pong => TextureSlot::Ping,
        _ => TextureSlot::Pong,
    };
    let current_view =
        texture_for_slot(textures, current).create_view(&wgpu::TextureViewDescriptor::default());
    let target_view = texture_for_slot(textures, target_slot)
        .create_view(&wgpu::TextureViewDescriptor::default());
    let history_view = textures
        .history
        .create_view(&wgpu::TextureViewDescriptor::default());
    let geometry_view = textures
        .geometry
        .create_view(&wgpu::TextureViewDescriptor::default());
    let bind_group = bind_group(
        device,
        layout,
        &current_view,
        &history_view,
        &geometry_view,
        uniform,
    );
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label_for_pass(pass_kind)),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(pipeline_for_pass(pipelines, pass_kind));
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
    target_slot
}

pub(super) fn copy_slot_to_readback(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    textures: &ScreenSpaceTextures,
    slot: TextureSlot,
    width: u32,
    height: u32,
    label: &'static str,
) -> (wgpu::Buffer, u32, usize) {
    let row_pitch = align_to(width * 4, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let size = row_pitch as u64 * height as u64;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        texture_for_slot(textures, slot).as_image_copy(),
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

pub(super) fn map_image_readback(
    device: &wgpu::Device,
    readback: &wgpu::Buffer,
    width: u32,
    height: u32,
    row_pitch: u32,
    field: &'static str,
) -> Result<Vec<[u8; 4]>, EngineError> {
    let bytes = map_readback_bytes(device, readback, field)?;
    let row_bytes = width as usize * 4;
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for row in bytes.chunks(row_pitch as usize).take(height as usize) {
        let source = row.get(..row_bytes).ok_or_else(|| {
            screen_gpu_error(
                "screen_space_gpu.image.layout",
                "mapped row was shorter than the required RGBA8 width",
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
        return Err(screen_gpu_error(
            "screen_space_gpu.image.pixels",
            format!("expected {expected} pixels, read {}", pixels.len()),
        ));
    }
    Ok(pixels)
}

pub(super) fn label_for_pass(kind: ScreenSpacePassKind) -> &'static str {
    match kind {
        ScreenSpacePassKind::MsaaResolve => "litd-screen-msaa-resolve-pass",
        ScreenSpacePassKind::SsaoGather => "litd-screen-ssao-gather-pass",
        ScreenSpacePassKind::SsaoBlur => "litd-screen-ssao-blur-pass",
        ScreenSpacePassKind::MotionVectors => "litd-screen-motion-vectors-pass",
        ScreenSpacePassKind::StylizedSsr => "litd-screen-stylized-ssr-pass",
        ScreenSpacePassKind::TaaResolve => "litd-screen-taa-resolve-pass",
        ScreenSpacePassKind::Fxaa => "litd-screen-fxaa-pass",
    }
}

fn input_texture(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    label: &'static str,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: extent(width, height),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn target_texture(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    label: &'static str,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: extent(width, height),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn texture_for_slot(textures: &ScreenSpaceTextures, slot: TextureSlot) -> &wgpu::Texture {
    match slot {
        TextureSlot::Source => &textures.source,
        TextureSlot::Ping => &textures.ping,
        TextureSlot::Pong => &textures.pong,
    }
}

fn rgba_bytes(pixels: &[[f32; 4]], width: u32, height: u32) -> Vec<u8> {
    padded_rows(width, height, |index, bytes| {
        let pixel = pixels[index];
        bytes.extend_from_slice(&[
            unit_to_u8(pixel[0]),
            unit_to_u8(pixel[1]),
            unit_to_u8(pixel[2]),
            unit_to_u8(pixel[3]),
        ]);
    })
}

fn geometry_bytes(input: &ScreenSpaceGpuInputImage) -> Vec<u8> {
    padded_rows(input.width, input.height, |index, bytes| {
        let depth = input.depth_pixels()[index];
        let motion = input.motion_pixels()[index];
        bytes.extend_from_slice(&[
            unit_to_u8(depth),
            unit_to_u8(motion[0] * 0.5 + 0.5),
            unit_to_u8(motion[1] * 0.5 + 0.5),
            255,
        ]);
    })
}

fn padded_rows(
    width: u32,
    height: u32,
    mut push_pixel: impl FnMut(usize, &mut Vec<u8>),
) -> Vec<u8> {
    let row_bytes = width as usize * 4;
    let row_pitch = align_to(width * 4, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) as usize;
    let mut bytes = Vec::with_capacity(row_pitch * height as usize);
    for y in 0..height as usize {
        for x in 0..width as usize {
            push_pixel(y * width as usize + x, &mut bytes);
        }
        bytes.extend(std::iter::repeat_n(0, row_pitch - row_bytes));
    }
    bytes
}

fn unit_to_u8(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    fragment_entry: &'static str,
    label: &'static str,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("litd_screen_fullscreen_vs"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment_entry),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::REPLACE),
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

fn pipeline_for_pass(
    pipelines: &ScreenSpacePipelines,
    kind: ScreenSpacePassKind,
) -> &wgpu::RenderPipeline {
    match kind {
        ScreenSpacePassKind::MsaaResolve => &pipelines.msaa_resolve,
        ScreenSpacePassKind::SsaoGather => &pipelines.ssao_gather,
        ScreenSpacePassKind::SsaoBlur => &pipelines.ssao_blur,
        ScreenSpacePassKind::MotionVectors => &pipelines.motion_vectors,
        ScreenSpacePassKind::StylizedSsr => &pipelines.stylized_ssr,
        ScreenSpacePassKind::TaaResolve => &pipelines.taa_resolve,
        ScreenSpacePassKind::Fxaa => &pipelines.fxaa,
    }
}

fn bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    source: &wgpu::TextureView,
    history: &wgpu::TextureView,
    geometry: &wgpu::TextureView,
    uniform: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("litd-screen-space-bind-group"),
        layout,
        entries: &[
            texture_entry(0, source),
            texture_entry(1, history),
            texture_entry(2, geometry),
            wgpu::BindGroupEntry {
                binding: 3,
                resource: uniform.as_entire_binding(),
            },
        ],
    })
}

fn texture_entry(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

fn texture_layout(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn buffer_layout(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn map_readback_bytes(
    device: &wgpu::Device,
    readback: &wgpu::Buffer,
    field: &'static str,
) -> Result<Vec<u8>, EngineError> {
    let slice = readback.slice(..);
    let (tx, rx) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|error| screen_gpu_error(field, format!("device poll failed: {error}")))?;
    rx.recv()
        .map_err(|error| screen_gpu_error(field, format!("map callback failed: {error}")))?
        .map_err(|error| screen_gpu_error(field, format!("buffer map failed: {error:?}")))?;
    let mapped = slice.get_mapped_range();
    let bytes = mapped.to_vec();
    drop(mapped);
    readback.unmap();
    Ok(bytes)
}

fn copy_layout(width: u32) -> wgpu::TexelCopyBufferLayout {
    wgpu::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(align_to(width * 4, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)),
        rows_per_image: None,
    }
}

fn extent(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

fn align_to(value: u32, alignment: u32) -> u32 {
    value.div_ceil(alignment) * alignment
}
