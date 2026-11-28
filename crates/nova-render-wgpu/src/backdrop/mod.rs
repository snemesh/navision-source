// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Frosted glass over what was drawn under it ([`nova_paint::Prim::Backdrop`]),
//! as nova-render makes it: the area around the glass gathered small over
//! the glass's opaque ground, halved down to where a 12-tap blur reaches
//! three deviations, blurred across and down, then drawn back rounded,
//! richer and bent at the edge (`glass.wgsl`).
//!
//! Unlike nova-render, nothing is drawn again: the canvas already holds
//! what lies under the glass, because the frame draws all of the glass's
//! area anew before it gathers it (`damage::spread`). A blur is kept, by
//! the glass's id, while nothing in its area is drawn again.

pub(crate) mod plan;

use crate::geom::Px;
use crate::gpu::Pipelines;
use crate::textures::Tex;
use bytemuck::{Pod, Zeroable};
use nova_anim::RectF;
use nova_paint::BackdropStyle;
use plan::Plan;
use std::collections::HashMap;
use wgpu::{Device, RenderPipeline, Texture, TextureFormat};

/// One pane of glass in this frame.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Pane {
    pub id: String,
    pub plan: Plan,
    /// Radius, blur, saturation, ground and lens: what its blur is made of.
    pub style: [f32; 8],
    /// The ground under it all, premultiplied, opaque.
    pub ground: [f32; 4],
    /// Made again this frame (decided once the frame's damage is known).
    pub remake: bool,
}

impl Pane {
    pub fn new(id: &str, rect: RectF, style: &BackdropStyle, scale: f64) -> Self {
        let g = style.ground.premultiplied();
        Self {
            id: id.to_owned(),
            plan: Plan::new(rect, style.blur, scale),
            style: [style.radius, style.blur, style.saturate, g[0], g[1], g[2], g[3], style.lens],
            ground: [g[0], g[1], g[2], 1.0],
            remake: false,
        }
    }
}

/// The uniforms of a step of `backdrop.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct StepData {
    a: [f32; 4],
    b: [f32; 4],
    ground: [f32; 4],
    out: [f32; 4],
}

struct Kept {
    plan: Plan,
    style: [f32; 8],
    /// The blurred backdrop, as the glass samples it.
    done: Tex,
    /// The textures of the steps before it, kept for the next make.
    steps: Vec<Texture>,
    used: u64,
}

impl Kept {
    fn bytes(&self) -> usize {
        let px = |t: &Texture| t.width() as usize * t.height() as usize * 4;
        px(&self.done.texture) + self.steps.iter().map(px).sum::<usize>()
    }
}

/// A blur nobody drew for this many frames lets go of its textures.
const EVICT_AFTER_FRAMES: u64 = 240;
/// Bytes of kept blurs and their steps besides the current frame's: the
/// shell's glass (bars, dock, menus, a few windows' frames) takes a few
/// MiB, as its steps are shrunk; this keeps a closed window's glass to come
/// back to without holding on to every pane a session ever showed.
const KEPT_BYTES: usize = 64 << 20;
/// The format of the steps: 8 bits a channel, as nova-render's.
const STEP_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

/// The pipelines of the blur, made once per device, and the blurs of the
/// target being drawn ([`Blurs`]).
pub(crate) struct Backdrops {
    layout: wgpu::BindGroupLayout,
    gather: RenderPipeline,
    half: RenderPipeline,
    blur: RenderPipeline,
    sampler: wgpu::Sampler,
    pub blurs: Blurs,
}

/// A target's blurs, kept by the glass's id: each target has its own, as
/// the same id in two targets is two panes of glass.
#[derive(Default)]
pub(crate) struct Blurs {
    kept: HashMap<String, Kept>,
    frame: u64,
    /// Panes made since [`Blurs::made`] was last asked.
    makes: u64,
}

impl Blurs {
    /// How many blurs are kept, and how many were made since the last call.
    pub fn made(&mut self) -> (usize, u64) {
        (self.kept.len(), std::mem::take(&mut self.makes))
    }
}

impl Backdrops {
    pub fn new(device: &Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nova backdrop"),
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
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                crate::gpu::sampler_entry(2),
            ],
        });
        let module = crate::gpu::module(device, "nova backdrop", include_str!("../wgsl/backdrop.wgsl"));
        let pl = crate::gpu::layout_of(device, "nova backdrop", &layout);
        let make = |entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_full"), compilation_options: Default::default(), buffers: &[] },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: STEP_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        // Clamped at the edges, as the steps' GL textures; linear, so a
        // sample between four texels is their mean.
        let sampler = crate::gpu::linear(device, "nova backdrop");
        Self { gather: make("fs_gather"), half: make("fs_half"), blur: make("fs_blur"), layout, sampler, blurs: Blurs::default() }
    }

    /// Whether the blur kept for `pane` was made of the same glass: then it
    /// is made again only if its area is drawn again.
    pub fn still(&self, pane: &Pane) -> bool {
        self.blurs.kept.get(&pane.id).is_some_and(|k| k.plan == pane.plan && k.style == pane.style)
    }

    /// The blurred texture `pane`'s glass samples, made ready for this frame:
    /// textures of the right size for a pane to be made again.
    pub fn texture(&mut self, device: &Device, pipelines: &Pipelines, pane: &Pane) -> Tex {
        let frame = self.blurs.frame;
        let fits = |k: &Kept| k.plan == pane.plan;
        if let Some(k) = self.blurs.kept.get_mut(&pane.id).filter(|k| fits(k)) {
            k.used = frame;
            k.style = pane.style;
            return k.done.clone();
        }
        let steps = pane.plan.steps();
        let mut textures: Vec<Texture> = steps.iter().map(|&px| step_texture(device, px)).collect();
        // Across, then down into `done`.
        let low = pane.plan.low();
        textures.push(step_texture(device, low));
        let done = step_texture(device, low);
        let view = done.create_view(&Default::default());
        let tex = Tex { group: pipelines.texture_group(device, &view), texture: done, size: low };
        self.blurs.kept.insert(pane.id.clone(), Kept { plan: pane.plan, style: pane.style, done: tex.clone(), steps: textures, used: frame });
        tex
    }

    /// Record the make of `pane`'s blur from what the canvas holds under it now.
    pub fn record(&mut self, device: &Device, encoder: &mut wgpu::CommandEncoder, canvas: &crate::gpu::Canvas, pane: &Pane) {
        let Some(k) = self.blurs.kept.get(&pane.id) else { return };
        self.blurs.makes += 1;
        let plan = &pane.plan;
        let canvas_size = [canvas.size.0 as f32, canvas.size.1 as f32, 0.0, 0.0];
        let steps = plan.steps();
        // Gathered small over the ground.
        let first = &k.steps[0];
        let data = StepData { a: plan.area.f32x4(), b: canvas_size, ground: pane.ground, out: out_of(steps[0]) };
        self.step(device, encoder, &self.gather, &data, &canvas.view, first);
        // Halved down to the blur's size.
        for (i, &size) in steps.iter().enumerate().skip(1) {
            let from = k.steps[i - 1].create_view(&Default::default());
            let data = StepData { a: [0.0; 4], b: [0.0; 4], ground: [0.0; 4], out: out_of(size) };
            self.step(device, encoder, &self.half, &data, &from, &k.steps[i]);
        }
        let low = plan.low();
        let (w, h) = (low.0 as f32, low.1 as f32);
        let last = k.steps[steps.len() - 1].create_view(&Default::default());
        let across = &k.steps[steps.len()];
        let blur = |dir: [f32; 2]| StepData { a: [dir[0], dir[1], plan.sigma, plan.reach], b: [0.0; 4], ground: [0.0; 4], out: out_of(low) };
        self.step(device, encoder, &self.blur, &blur([1.0 / w, 0.0]), &last, across);
        let across_view = across.create_view(&Default::default());
        self.step(device, encoder, &self.blur, &blur([0.0, 1.0 / h]), &across_view, &k.done.texture);
    }

    fn step(&self, device: &Device, encoder: &mut wgpu::CommandEncoder, pipeline: &RenderPipeline, data: &StepData, from: &wgpu::TextureView, to: &Texture) {
        let uniform = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor { label: Some("nova backdrop step"), contents: bytemuck::bytes_of(data), usage: wgpu::BufferUsages::UNIFORM },
        );
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nova backdrop step"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(from) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        let view = to.create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("nova backdrop step"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Call once per frame drawn: blurs nobody drew lately go, and the
    /// oldest while they take more than [`KEPT_BYTES`].
    pub fn end_frame(&mut self) {
        self.blurs.end_frame();
    }
}

impl Blurs {
    fn end_frame(&mut self) {
        let frame = self.frame;
        self.kept.retain(|_, k| frame - k.used < EVICT_AFTER_FRAMES);
        let mut bytes: usize = self.kept.values().filter(|k| k.used < frame).map(Kept::bytes).sum();
        if bytes > KEPT_BYTES {
            let mut old: Vec<(u64, String)> = self.kept.iter().filter(|(_, k)| k.used < frame).map(|(id, k)| (k.used, id.clone())).collect();
            old.sort_unstable();
            for (_, id) in old {
                if bytes <= KEPT_BYTES {
                    break;
                }
                if let Some(k) = self.kept.remove(&id) {
                    bytes -= k.bytes();
                }
            }
        }
        self.frame += 1;
    }
}

fn out_of(px: (u32, u32)) -> [f32; 4] {
    [px.0 as f32, px.1 as f32, 0.0, 0.0]
}

fn step_texture(device: &Device, px: (u32, u32)) -> Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("nova backdrop"),
        size: wgpu::Extent3d { width: px.0.max(1), height: px.1.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: STEP_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

/// The veil of glass at `rect`: its colour (premultiplied), then the middle
/// it is laid on, x0 y0 x1 y1 in whole pixels of the glass, as the plate
/// over it leaves that middle out. All zero: none.
pub(crate) fn veil(rect: RectF, style: &BackdropStyle, scale: f64) -> ([f32; 4], [f32; 4]) {
    let glass = crate::geom::snap_rect(rect, scale);
    match crate::geom::middle(rect, style.veil_in, scale).filter(|_| style.veil.a > 0.0) {
        Some(m) => {
            let (x, y) = ((m.x - glass.x) as f32, (m.y - glass.y) as f32);
            (style.veil.premultiplied(), [x, y, x + m.w as f32, y + m.h as f32])
        }
        None => ([0.0; 4], [0.0; 4]),
    }
}

/// The glass of `pane` at `rect` as an instance of `glass.wgsl`, and where it lands.
pub(crate) fn glass(pane: &Pane, rect: RectF, style: &BackdropStyle, scale: f64) -> (crate::items::GlassData, Px) {
    let dst = pane.plan.glass;
    let (veil, veil_box) = veil(rect, style, scale);
    let s = scale as f32;
    let p0 = [style.radius * s, style.saturate, style.lens * s, style.alpha.max(0.0)];
    let data = crate::items::GlassData { dst: dst.f32x4(), inner: pane.plan.inner(), veil, veil_box, p0 };
    (data, dst)
}
