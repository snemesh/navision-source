// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Two Gaussian passes over a cached text texture. Temporary effect textures
//! age after the span settles; blur never enters the raster/shape key.

use crate::{gpu, textures::{Tex, Textures}};
use bytemuck::{Pod, Zeroable};
use wgpu::{Device, Queue};

// Same working-set budget as text: keep active effect textures, evicting
// older bytes first. Large visible runs stay complete.
const EFFECT_BYTES: usize = 64 << 20;
// Textures ages before advancing its frame: one keeps a texture through
// its last drawn frame, then drops it at the end of the first unused one.
const EFFECT_FRAMES: u64 = 1;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Data {
    // Axis in texels, sigma, integer support.
    kernel: [f32; 4],
    // Output size, source offset (transparent padding on the first pass).
    mapping: [f32; 4],
}

#[derive(Clone)]
struct Made {
    // Keep its unique source identity alive as long as the key is kept.
    _source: Tex,
    done: Tex,
}

pub(crate) struct Fog {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    cache: Textures<(wgpu::Texture, u32), Made>,
}

impl Fog {
    pub fn new(device: &Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nova text fog"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false, min_binding_size: None }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                gpu::sampler_entry(2),
            ],
        });
        let module = gpu::module(device, "nova text fog", include_str!("wgsl/text_fog.wgsl"));
        let pl = gpu::layout_of(device, "nova text fog", &layout);
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nova text fog"), layout: Some(&pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"),
                compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(), depth_stencil: None, multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"),
                compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm, blend: None, write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None, cache: None,
        });
        Self { layout, pipeline, sampler: gpu::linear(device, "nova text fog"),
            cache: Textures::new(EFFECT_BYTES, EFFECT_FRAMES) }
    }

    pub fn end_frame(&mut self) { self.cache.end_frame(); }
    pub fn bytes(&self) -> usize { self.cache.bytes() }

    pub fn texture(&mut self, device: &Device, queue: &Queue, pipelines: &gpu::Pipelines,
        source: &Tex, sigma: f32, pad: u32) -> Tex
    {
        let key = (source.texture.clone(), sigma.to_bits());
        if let Some(made) = self.cache.get(&key) { return made.done }
        let size = (source.size.0 + 2 * pad, source.size.1 + 2 * pad);
        let across = texture(device, size);
        let done = texture(device, size);
        let view = done.create_view(&Default::default());
        let result = Tex { group: pipelines.texture_group(device, &view), texture: done, size };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("nova text fog") });
        let data = |dir: [f32; 2], offset: f32| Data { kernel: [dir[0], dir[1], sigma, (3.0 * sigma).ceil()],
            mapping: [size.0 as f32, size.1 as f32, offset, offset] };
        self.pass(device, &mut encoder, &source.texture, &across, data([1.0, 0.0], pad as f32));
        self.pass(device, &mut encoder, &across, &result.texture, data([0.0, 1.0], 0.0));
        queue.submit([encoder.finish()]);
        let bytes = (size.0 as usize * size.1 as usize + source.size.0 as usize * source.size.1 as usize) * 4;
        self.cache.insert(key, Made { _source: source.clone(), done: result.clone() }, bytes);
        result
    }

    fn pass(&self, device: &Device, encoder: &mut wgpu::CommandEncoder, from: &wgpu::Texture, to: &wgpu::Texture, data: Data) {
        let uniform = wgpu::util::DeviceExt::create_buffer_init(device, &wgpu::util::BufferInitDescriptor {
            label: Some("nova text fog"), contents: bytemuck::bytes_of(&data), usage: wgpu::BufferUsages::UNIFORM,
        });
        let from_view = from.create_view(&Default::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nova text fog"), layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&from_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        let view = to.create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("nova text fog"), color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view, depth_slice: None, resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })], ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn texture(device: &Device, size: (u32, u32)) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("nova text fog"),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
        mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[],
    })
}
