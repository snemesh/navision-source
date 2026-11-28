// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The canvas: a texture the frame is drawn into and kept in between, so a
//! frame draws only its damage, glass can read what lies under it, and the
//! caller's target (a swapchain image whose old contents are gone) gets the
//! whole of it with one blit.

use wgpu::{Device, RenderPipeline, Texture, TextureFormat, TextureView};

pub(crate) struct Canvas {
    pub texture: Texture,
    pub view: TextureView,
    pub size: (u32, u32),
}

impl Canvas {
    pub fn new(device: &Device, format: TextureFormat, size: (u32, u32)) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nova canvas"),
            size: wgpu::Extent3d { width: size.0.max(1), height: size.1.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        Self { texture, view, size }
    }
}

/// Copies the canvas onto a target of one format.
pub(crate) struct Blit {
    pipeline: RenderPipeline,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    /// The target encodes sRGB on write.
    srgb: bool,
}

/// What of the frame before a theme changed is still drawn over the new
/// one as a new theme opens (`nova_shell_live::reveal`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Uncover {
    /// All of it outside this circle (physical px of the target).
    Circle { x: f32, y: f32, radius: f32 },
    /// All of it, this opaque.
    Fade(f32),
}

impl Blit {
    pub fn new(device: &Device, target: TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nova blit"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let module = super::module(device, "nova blit", include_str!("../wgsl/blit.wgsl"));
        let pl = super::layout_of(device, "nova blit", &layout);
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nova blit"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: target, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nova blit"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { pipeline, layout, uniform, srgb: target.is_srgb() }
    }

    /// Record the copy of `canvas` onto `target` (both the same size), with
    /// `old` still over it where `uncover` says.
    pub fn record(
        &self,
        device: &Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        canvas: &Canvas,
        old: Option<(&Canvas, Uncover)>,
        target: &TextureView,
    ) {
        let uncover = match old.map(|(_, u)| u) {
            None => [0.0; 4],
            Some(Uncover::Circle { x, y, radius }) => [x, y, radius, 1.0],
            Some(Uncover::Fade(alpha)) => [0.0, 0.0, alpha, 2.0],
        };
        let values: [f32; 8] = [if self.srgb { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0, uncover[0], uncover[1], uncover[2], uncover[3]];
        queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&values));
        let old_view = old.map_or(&canvas.view, |(o, _)| &o.view);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nova blit"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&canvas.view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(old_view) },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("nova blit"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}
