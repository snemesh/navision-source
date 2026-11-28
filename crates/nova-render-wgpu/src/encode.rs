// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The frame's draws recorded: the damage cleared, then every item over it,
//! each damaged rect drawn with a scissor of its own (they are apart, so
//! their order does not matter). Glass made again this frame ends the pass
//! where it comes: its blur is made from the canvas as drawn so far, and
//! the next pass goes on over it.

use crate::backdrop::{Backdrops, Pane};
use crate::geom::Px;
use crate::gpu::{Canvas, Kind, Pipelines};
use crate::items::{Draw, Item};
use wgpu::{BindGroup, CommandEncoder, Device, RenderPass};

/// The bind groups of this frame's instances, by kind.
pub(crate) struct Groups<'a> {
    pub fill: Option<&'a BindGroup>,
    pub plate: Option<&'a BindGroup>,
    pub shadow: Option<&'a BindGroup>,
    pub image: Option<&'a BindGroup>,
    pub glass: Option<&'a BindGroup>,
    pub star: Option<&'a BindGroup>,
}

impl<'a> Groups<'a> {
    fn get(&self, kind: Kind) -> Option<&'a BindGroup> {
        match kind {
            Kind::Fill => self.fill,
            Kind::Plate => self.plate,
            Kind::Shadow => self.shadow,
            Kind::Image => self.image,
            Kind::Glass => self.glass,
            Kind::Star => self.star,
        }
    }
}

/// What a frame is recorded with.
pub(crate) struct Gpu<'a> {
    pub device: &'a Device,
    pub pipelines: &'a Pipelines,
    pub canvas: &'a Canvas,
    pub groups: Groups<'a>,
}

/// Record the frame: `fills` instances clear the damage first.
pub(crate) fn frame(gpu: &Gpu<'_>, backdrops: &mut Backdrops, panes: &[Pane], encoder: &mut CommandEncoder, items: &[Item], damage: &[Px], fills: u32) {
    let mut made = vec![false; panes.len()];
    let mut start = 0;
    let mut first = true;
    loop {
        // Up to the next glass to make: it is made before it is drawn.
        let end = items[start..]
            .iter()
            .position(|it| matches!(it.draw, Draw::Glass(p, ..) if panes[p].remake && !made[p]))
            .map_or(items.len(), |k| start + k);
        {
            let mut pass = begin(encoder, &gpu.canvas.view);
            let mut at = Bound::default();
            if first {
                if let Some(group) = gpu.groups.fill {
                    pass.set_pipeline(gpu.pipelines.of(Kind::Fill));
                    pass.set_bind_group(0, group, &[]);
                    pass.draw(0..6, 0..fills);
                }
                first = false;
            }
            for d in damage {
                for it in &items[start..end] {
                    if let Some(sc) = it.scissor(*d) {
                        draw(&mut pass, gpu, &mut at, it, sc);
                    }
                }
            }
        }
        if end == items.len() {
            return;
        }
        if let Draw::Glass(p, ..) = items[end].draw {
            backdrops.record(gpu.device, encoder, gpu.canvas, &panes[p]);
            made[p] = true;
        }
        start = end;
    }
}

fn begin<'e>(encoder: &'e mut CommandEncoder, view: &wgpu::TextureView) -> RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("nova draw"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    })
}

/// What the pass has bound, so an item like the one before binds nothing.
#[derive(Default)]
struct Bound {
    kind: Option<Kind>,
    scissor: Option<Px>,
}

fn draw(pass: &mut RenderPass<'_>, gpu: &Gpu<'_>, at: &mut Bound, it: &Item, sc: Px) {
    let (kind, k, texture) = match &it.draw {
        Draw::Plate(k) => (Kind::Plate, *k, None),
        Draw::Shadow(k) => (Kind::Shadow, *k, None),
        Draw::Image(k, g) => (Kind::Image, *k, Some(g)),
        Draw::Glass(_, k, g) => (Kind::Glass, *k, Some(g)),
        Draw::Star(k) => (Kind::Star, *k, None),
    };
    let Some(group) = gpu.groups.get(kind) else { return };
    if at.kind != Some(kind) {
        pass.set_pipeline(gpu.pipelines.of(kind));
        pass.set_bind_group(0, group, &[]);
        at.kind = Some(kind);
    }
    if at.scissor != Some(sc) {
        pass.set_scissor_rect(sc.x as u32, sc.y as u32, sc.w as u32, sc.h as u32);
        at.scissor = Some(sc);
    }
    if let Some(g) = texture {
        pass.set_bind_group(1, g, &[]);
    }
    pass.draw(0..6, k..k + 1);
}
