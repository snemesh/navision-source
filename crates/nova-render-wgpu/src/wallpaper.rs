// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The wallpapers, baked into textures by their own shaders and then drawn
//! as pictures: the desktop's under everything (the satin at a resolution
//! of its own, then the screen's pixels with the grain, as nova-render's
//! `painter/wallpaper` does), and miniatures ([`nova_paint::Prim::Wallpaper`]).
//! A bake happens only when the look, the drift phase, the dust or the size
//! change. The still stars of the dust are baked in; the twinkling few are
//! the frame's own ([`crate::stars`]).

use crate::geom::Px;
use crate::scene::Wall;
use crate::stars::StarData;
use crate::textures::Tex;
use bytemuck::{Pod, Zeroable};
use nova_paint::stars::Star;
use nova_paint::WallpaperLook;
use nova_theme::WallStyle;
use wgpu::{Device, Queue, RenderPipeline, TextureFormat};

/// The uniforms of `wallpaper.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
struct WallData {
    colors: [[f32; 4]; 5],
    p0: [f32; 4],
    p1: [f32; 4],
}

/// The satin is baked into a texture of at most this many texels and drawn
/// over the screen from there, as nova-render does (`satin.rs`): its folds
/// are hundreds of pixels across, so a texel per few pixels cannot be seen,
/// while each texel costs a few dozen sines.
const SATIN_TEXELS: i64 = 960 * 540;

/// Pixels per satin texel each way on a screen of `px`: the fewest that
/// keep the satin within [`SATIN_TEXELS`].
fn satin_size(px: (u32, u32)) -> (u32, u32) {
    let area = i64::from(px.0.max(1)) * i64::from(px.1.max(1));
    let mut step = 1;
    while area > SATIN_TEXELS * step * step {
        step += 1;
    }
    let step = step as u32;
    (px.0.max(1).div_ceil(step), px.1.max(1).div_ceil(step))
}

pub(crate) struct Walls {
    layout: wgpu::BindGroupLayout,
    satin: RenderPipeline,
    satin_low: RenderPipeline,
    hills: RenderPipeline,
    /// The hills straight onto the canvas's format: no satin, no grain.
    hills_desktop: RenderPipeline,
    grain: RenderPipeline,
    sampler: wgpu::Sampler,
    /// The canvas's format, the desktop's wallpaper is baked in.
    format: TextureFormat,
    /// The desktop's, with what it was baked of, the last drawn last: up to
    /// [`DESKTOPS`], so a new one dissolving in over the one before it
    /// bakes each once; one at rest ([`Walls::settle`]).
    desktop: Vec<(Baked, Tex)>,
    /// The star dust of a screen size, laid out once per size.
    field: Option<((f32, f32), Vec<Star>)>,
}

/// How many bakes of the desktop's wallpaper are kept while a new one
/// dissolves in: the one shown, the one before it and, a change in the
/// middle of the one before it, the one under that.
const DESKTOPS: usize = 3;

/// What the desktop's wallpaper was baked of: its look, phase, pixels and
/// whether it has dust.
type Baked = (WallpaperLook, f32, (u32, u32), bool);

/// Format of the satin's own texture: half floats keep the light over 1,
/// which the grain may bring back under it.
const SATIN_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

impl Walls {
    pub fn new(device: &Device, pipelines: &crate::gpu::Pipelines, format: TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nova wall"),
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
        let module = crate::gpu::module(device, "nova wall", include_str!("wgsl/wallpaper.wgsl"));
        let pl = crate::gpu::layout_of(device, "nova wall", &layout);
        let make = |entry: &str, format: TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let sampler = crate::gpu::linear(device, "nova wall");
        let _ = pipelines;
        Self {
            satin: make("fs_satin", TextureFormat::Rgba8Unorm),
            satin_low: make("fs_satin", SATIN_FORMAT),
            hills: make("fs_hills", TextureFormat::Rgba8Unorm),
            hills_desktop: make("fs_hills", format),
            grain: make("fs_grain", format),
            layout,
            sampler,
            format,
            desktop: Vec::new(),
            field: None,
        }
    }

    /// The stars of a screen of `size` (logical px).
    pub fn field(&mut self, size: (f32, f32)) -> &[Star] {
        if self.field.as_ref().is_none_or(|(s, _)| *s != size) {
            self.field = Some((size, nova_paint::stars::field(size)));
        }
        self.field.as_ref().map_or(&[], |(_, stars)| stars.as_slice())
    }

    /// The desktop's wallpaper of a screen of `size` at `scale` (a canvas
    /// of `px`), baked again only when its look, phase, dust or size changed.
    #[allow(clippy::too_many_arguments)] // a GPU bake: the device, its pipelines, what and how big
    pub fn desktop(
        &mut self,
        device: &Device,
        queue: &Queue,
        pipelines: &crate::gpu::Pipelines,
        wall: &Wall,
        size: (f32, f32),
        scale: f64,
        px: (u32, u32),
    ) -> Tex {
        let (look, phase) = (&wall.look, wall.phase);
        let key = (*look, phase, px, wall.dust);
        if let Some(i) = self.desktop.iter().position(|(k, _)| *k == key) {
            let kept = self.desktop.remove(i);
            let tex = kept.1.clone();
            self.desktop.push(kept);
            return tex;
        }
        let mut encoder = device.create_command_encoder(&Default::default());
        let out = texture(device, "nova desktop", px, self.format);
        match look.style {
            WallStyle::Satin => {
                let low_px = satin_size(px);
                let low = texture(device, "nova satin", low_px, SATIN_FORMAT);
                let data = wall_data(look, px, phase, 0.0, low_px);
                self.pass(device, &mut encoder, &self.satin_low, &data, &low, None);
                let grain = wall_data(look, px, phase, 0.0, px);
                self.pass(device, &mut encoder, &self.grain, &grain, &out, Some(&low));
            }
            WallStyle::Hills => {
                // Baked whole at the screen's pixels: its rims stay a sharp pixel.
                let data = wall_data(look, px, 0.0, 0.0, px);
                self.pass(device, &mut encoder, &self.hills_desktop, &data, &out, None);
            }
        }
        if wall.dust {
            let dark = look.dark;
            let still: Vec<StarData> = self.field(size).iter().filter(|s| !s.twinkles).map(|s| crate::stars::still(s, scale as f32, dark)).collect();
            stars_onto(device, &mut encoder, pipelines, &still, &out, px);
        }
        queue.submit([encoder.finish()]);
        let view = out.create_view(&Default::default());
        let tex = Tex { group: pipelines.texture_group(device, &view), texture: out, size: px };
        if self.desktop.len() == DESKTOPS {
            self.desktop.remove(0);
        }
        self.desktop.push((key, tex.clone()));
        tex
    }

    /// A wallpaper at rest: the bakes of the ones it dissolved in over go,
    /// only the one drawn last is kept.
    pub fn settle(&mut self) {
        let older = self.desktop.len().saturating_sub(1);
        self.desktop.drain(..older);
    }

    /// A miniature of `look` `px` texels big, its corners rounded to `radius`
    /// physical px: a texture to keep.
    pub fn preview(&self, device: &Device, queue: &Queue, pipelines: &crate::gpu::Pipelines, look: &WallpaperLook, px: (u32, u32), radius: f32) -> Tex {
        let out = texture(device, "nova wallpaper preview", px, TextureFormat::Rgba8Unorm);
        let data = wall_data(look, px, 0.0, radius, px);
        let mut encoder = device.create_command_encoder(&Default::default());
        let pipeline = match look.style {
            WallStyle::Satin => &self.satin,
            WallStyle::Hills => &self.hills,
        };
        self.pass(device, &mut encoder, pipeline, &data, &out, None);
        queue.submit([encoder.finish()]);
        let view = out.create_view(&Default::default());
        Tex { group: pipelines.texture_group(device, &view), texture: out, size: px }
    }

    fn pass(
        &self,
        device: &Device,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &RenderPipeline,
        data: &WallData,
        out: &wgpu::Texture,
        from: Option<&wgpu::Texture>,
    ) {
        let uniform = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor { label: Some("nova wall"), contents: bytemuck::bytes_of(data), usage: wgpu::BufferUsages::UNIFORM },
        );
        // A 1×1 stand-in where the pass reads no texture.
        let dummy;
        let from = match from {
            Some(t) => t,
            None => {
                dummy = texture(device, "nova wall none", (1, 1), TextureFormat::Rgba8Unorm);
                &dummy
            }
        };
        let from_view = from.create_view(&Default::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nova wall"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&from_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        let view = out.create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("nova wall"),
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
}

/// `stars` drawn over `out` (`px` big), as the still texture's stars lie
/// over nova-render's wallpaper: white, premultiplied.
fn stars_onto(device: &Device, encoder: &mut wgpu::CommandEncoder, pipelines: &crate::gpu::Pipelines, stars: &[StarData], out: &wgpu::Texture, px: (u32, u32)) {
    if stars.is_empty() {
        return;
    }
    let init = |label, contents: &[u8], usage| {
        wgpu::util::DeviceExt::create_buffer_init(device, &wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
    };
    let globals = init("nova wall stars globals", bytemuck::cast_slice(&[px.0 as f32, px.1 as f32, 0.0, 0.0]), wgpu::BufferUsages::UNIFORM);
    let instances = init("nova wall stars", bytemuck::cast_slice(stars), wgpu::BufferUsages::STORAGE);
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("nova wall stars"),
        layout: &pipelines.shapes,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: instances.as_entire_binding() },
        ],
    });
    let view = out.create_view(&Default::default());
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("nova wall stars"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    });
    pass.set_pipeline(pipelines.of(crate::gpu::Kind::Star));
    pass.set_bind_group(0, &group, &[]);
    pass.draw(0..6, 0..stars.len() as u32);
}

fn texture(device: &Device, label: &str, px: (u32, u32), format: TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: px.0.max(1), height: px.1.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

/// The uniforms for `look` drawn as if over `screen` px (its aspect), at
/// drift `time`, corners `radius`, into a texture of `out` texels.
fn wall_data(look: &WallpaperLook, screen: (u32, u32), time: f32, radius: f32, out: (u32, u32)) -> WallData {
    WallData {
        colors: look.colors.map(|c| c.premultiplied()),
        p0: [screen.0 as f32, screen.1 as f32, time, if look.dark { 1.0 } else { 0.0 }],
        p1: [radius, 0.0, out.0 as f32, out.1 as f32],
    }
}

/// Where a miniature at `rect` lands and how many texels it is baked at,
/// as nova-render's `wallpaper_preview`: its whole logical pixels, scaled.
pub(crate) fn preview_place(rect: nova_anim::RectF, scale: f64) -> (Px, (u32, u32)) {
    let area = crate::geom::to_area(rect);
    let s = scale as f32;
    let px = ((area.w as f32 * s).round().max(1.0) as u32, (area.h as f32 * s).round().max(1.0) as u32);
    let at = crate::geom::snap_point((area.x as f32, area.y as f32), scale);
    (Px::new(at.0, at.1, px.0 as i32, px.1 as i32), px)
}

/// A miniature of `px` texels no bigger than `max` a side: both sides by
/// the same factor, which it returns (1 when it fits), each at least 1.
pub(crate) fn preview_fit(px: (u32, u32), max: u32) -> ((u32, u32), f32) {
    let k = (max as f32 / px.0.max(px.1) as f32).min(1.0);
    let side = |s: u32| ((s as f32 * k).round() as u32).clamp(1, max);
    ((side(px.0), side(px.1)), k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_miniature_fits_the_gpu() {
        assert_eq!(preview_fit((300, 200), 16384), ((300, 200), 1.0), "what fits stays");
        assert_eq!(preview_fit((20000, 10), 10000), ((10000, 5), 0.5), "both sides by the same factor");
        assert_eq!(preview_fit((u32::MAX, 1), 8192).0, (8192, 1), "a thin one keeps a texel");
    }

    #[test]
    fn the_satin_stays_within_its_texels() {
        assert_eq!(satin_size((960, 540)), (960, 540), "a small screen gets a texel a pixel");
        let (w, h) = satin_size((3840, 2160));
        assert!(i64::from(w) * i64::from(h) <= SATIN_TEXELS && w == 960, "{w}×{h}");
    }

    // T41: while a new wallpaper dissolves in over the one before it, each
    // frame of its 450 ms draws both (the client's `LocalWall::dissolve`):
    // each is baked once, not again for every frame.
    #[test]
    fn a_dissolving_wallpaper_keeps_both_bakes() {
        let Some((device, queue)) = crate::offscreen::for_test() else {
            return;
        };
        let format = TextureFormat::Rgba8Unorm;
        let pipelines = crate::gpu::Pipelines::new(&device, format);
        let mut walls = Walls::new(&device, &pipelines, format);
        let colors = [0x3A6FD8, 0x8A5CF0, 0xF2A97E].map(nova_theme::Color::hex);
        let wall = |style, base| Wall { look: WallpaperLook::new(style, nova_theme::Color::hex(base), &colors, false), phase: 0.0, dust: false, time: 0.0 };
        let (before, chosen) = (wall(WallStyle::Satin, 0x101020), wall(WallStyle::Hills, 0x203010));
        let mut bake = |w: &Wall| walls.desktop(&device, &queue, &pipelines, w, (320.0, 180.0), 1.0, (320, 180)).texture;
        let (b, c) = (bake(&before), bake(&chosen));
        assert_ne!(b, c, "two looks, two textures");
        for frame in 0..3 {
            assert_eq!(bake(&before), b, "frame {frame}: the one before it is not baked again");
            assert_eq!(bake(&chosen), c, "frame {frame}: the new one is not baked again");
        }
    }
}
