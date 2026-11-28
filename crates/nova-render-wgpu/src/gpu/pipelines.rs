// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The render pipelines, compiled once per renderer: shapes (plates,
//! shadows, fills, the wallpaper's stars), textures (pictures, text, windows) and the blit of the
//! canvas onto the caller's target.

use wgpu::{BindGroupLayout, Device, PipelineLayout, RenderPipeline, Sampler, ShaderModule, TextureFormat};

const COMMON: &str = include_str!("../wgsl/common.wgsl");

/// What a pipeline draws instances of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Fill,
    Plate,
    Shadow,
    Image,
    Glass,
    Star,
}

pub(crate) struct Pipelines {
    /// Group 0 of every shape: the globals and the instances.
    pub shapes: BindGroupLayout,
    /// Group 1 of images: the texture and its sampler.
    pub texture: BindGroupLayout,
    pub sampler: Sampler,
    fill: RenderPipeline,
    plate: RenderPipeline,
    shadow: RenderPipeline,
    image: RenderPipeline,
    glass: RenderPipeline,
    star: RenderPipeline,
}

impl Pipelines {
    /// Pipelines that draw onto a canvas of `format`.
    pub fn new(device: &Device, format: TextureFormat) -> Self {
        let shapes = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nova shapes"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let texture = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nova texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                sampler_entry(1),
            ],
        });
        let sampler = linear(device, "nova linear");
        let blend = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let fill = pipeline(device, "fill", include_str!("../wgsl/fill.wgsl"), &[&shapes], format, None);
        let plate = pipeline(device, "plate", include_str!("../wgsl/plate.wgsl"), &[&shapes], format, blend);
        let shadow = pipeline(device, "shadow", include_str!("../wgsl/shadow.wgsl"), &[&shapes], format, blend);
        let image = pipeline(device, "image", include_str!("../wgsl/image.wgsl"), &[&shapes, &texture], format, blend);
        let glass = pipeline(device, "glass", include_str!("../wgsl/glass.wgsl"), &[&shapes, &texture], format, blend);
        let star = pipeline(device, "star", include_str!("../wgsl/star.wgsl"), &[&shapes], format, blend);
        Self { shapes, texture, sampler, fill, plate, shadow, image, glass, star }
    }

    pub fn of(&self, kind: Kind) -> &RenderPipeline {
        match kind {
            Kind::Fill => &self.fill,
            Kind::Plate => &self.plate,
            Kind::Shadow => &self.shadow,
            Kind::Image => &self.image,
            Kind::Glass => &self.glass,
            Kind::Star => &self.star,
        }
    }

    /// A bind group of `view` for an image instance.
    pub fn texture_group(&self, device: &Device, view: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nova texture"),
            layout: &self.texture,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        })
    }
}

/// A pipeline of the instances in `body` (with [`COMMON`] before it),
/// blended by `blend` (`None`: replacing what is there).
pub(crate) fn pipeline(
    device: &Device,
    name: &str,
    body: &str,
    groups: &[&BindGroupLayout],
    format: TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(name),
        source: wgpu::ShaderSource::Wgsl(format!("{COMMON}\n{body}").into()),
    });
    let groups: Vec<Option<&BindGroupLayout>> = groups.iter().map(|g| Some(*g)).collect();
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(name), bind_group_layouts: &groups, immediate_size: 0 });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(name),
        layout: Some(&layout),
        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// A fragment shader's filtering sampler at `binding`.
pub(crate) fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    let ty = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
    wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None }
}

/// A linear sampler, as Smithay's GLES textures: drawn 1:1 it samples texel centres.
pub(crate) fn linear(device: &Device, label: &str) -> Sampler {
    let (mag_filter, min_filter) = (wgpu::FilterMode::Linear, wgpu::FilterMode::Linear);
    device.create_sampler(&wgpu::SamplerDescriptor { label: Some(label), mag_filter, min_filter, ..Default::default() })
}

/// The WGSL `source` compiled.
pub(crate) fn module(device: &Device, label: &str, source: &str) -> ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(label), source: wgpu::ShaderSource::Wgsl(source.into()) })
}

/// The layout of a pipeline of one bind group.
pub(crate) fn layout_of(device: &Device, label: &str, group: &BindGroupLayout) -> PipelineLayout {
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: &[Some(group)], immediate_size: 0 })
}
