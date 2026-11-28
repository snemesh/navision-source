// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A scene's prims made into the frame's instances (`items`), each with
//! what it was and where it landed (`Seen`), back to front: what
//! nova-render's `Canvas::draw` does for GLES, for wgpu.

use crate::backdrop::{self, Pane};
use crate::damage::{Key, Seen};
use crate::geom::{clip_px, snap_rect, texel_rect, Px};
use crate::items::{Draw, ImageData, Item};
use crate::renderer::{Orb, Renderer};
use crate::scene::{Scene, Surface, Wall};
use crate::textures::{upload, Tex};
use nova_anim::RectF;
use nova_paint::{BackdropStyle, Bitmap, Icon, Prim};
use nova_theme::Color;

impl Renderer {
    pub(crate) fn prepare(&mut self, scene: &Scene<'_>, all: Px) -> (Vec<Item>, Vec<Seen>) {
        let mut items = Vec::new();
        let mut seen = Vec::new();
        let scale = scene.scale;
        if let Some(desktop) = &scene.wall {
            let wall = &desktop.wall;
            let px = (all.w as u32, all.h as u32);
            // While a new one dissolves in: the look before it under it,
            // whole — or, a change in the middle of the one before it, at
            // its opacity then over the look under it.
            let layer = |(look, alpha): (nova_paint::WallpaperLook, f32)| (Wall { look, ..*wall }, alpha.clamp(0.0, 1.0));
            let (beneath, held) = desktop.beneath.map(layer).map_or((None, 1.0), |(w, a)| (Some((w, 1.0)), a));
            let (under, alpha) = desktop.under.map(layer).map_or((None, 1.0), |(w, a)| (Some((w, held)), a));
            let layers: Vec<(Wall, f32)> = beneath.into_iter().chain(under).chain([(*wall, alpha)]).collect();
            for (w, a) in &layers {
                let tex = self.walls.desktop(&self.device, &self.queue, &self.pipelines, w, scene.size, scale, px);
                let i = self.images.push(ImageData::whole(all, *a));
                items.push(Item { draw: Draw::Image(i, tex.group), bounds: all, clip: None });
                seen.push(Seen { key: Key::Wall(w.look, w.phase, w.dust), alpha: *a, clip: None, bounds: all });
            }
            // At rest only the one shown stays baked.
            if layers.len() == 1 {
                self.walls.settle();
            }
            if wall.dust {
                let twinkling: Vec<_> = self.walls.field(scene.size).iter().filter(|s| s.twinkles).copied().collect();
                for star in twinkling {
                    let Some((data, at)) = crate::stars::twinkling(&star, wall.time, wall.look.dark, scale) else { continue };
                    let k = self.stars.push(data);
                    items.push(Item { draw: Draw::Star(k), bounds: at, clip: None });
                    seen.push(Seen { key: Key::Star(star.cell, data.p1[0]), alpha: 1.0, clip: None, bounds: at });
                }
            }
        }
        let mut alpha = 1.0f32;
        let mut blur = 0.0;
        let mut clip: Option<Px> = None;
        let prims = scene.prims;
        let mut i = 0;
        while i < prims.len() {
            let prim = &prims[i];
            i += 1;
            match prim {
                Prim::TextEffect { blur: value } => {
                    blur = nova_paint::text_effect::blur(*value);
                    continue;
                }
                Prim::Opacity(a) => {
                    alpha = a.clamp(0.0, 1.0);
                    continue;
                }
                Prim::Clip(c) => {
                    clip = c.map(|r| clip_px(r, scale));
                    continue;
                }
                _ => {}
            }
            // Nothing is drawn of what Opacity hides; other programs' pixels are drawn as they are.
            if alpha <= 0.0 && !matches!(prim, Prim::Content { .. } | Prim::Layers(_)) {
                continue;
            }
            let start = items.len();
            match prim {
                Prim::Shadow { id, frame, style } => {
                    // The shadows of one shape: the room around it is the widest of theirs.
                    let group_id = Prim::shadow_group(id);
                    let mut group = vec![*style];
                    let mut j = i;
                    while let Some(Prim::Shadow { id: next, frame: f2, style: s2 }) = prims.get(j) {
                        if Prim::shadow_group(next) != group_id || f2 != frame || s2.radius != style.radius {
                            break;
                        }
                        group.push(*s2);
                        j += 1;
                    }
                    // Each shadow is a thing seen of its own: any of them may change.
                    for (d, p) in group.iter().zip(&prims[i - 1..j]) {
                        let (data, bounds) = crate::shadow::shadow(*frame, style.radius, d, &group, scale, alpha);
                        let k = self.shadows.push(data);
                        items.push(Item { draw: Draw::Shadow(k), bounds, clip });
                        seen.push(Seen { key: Key::Prim(p.clone()), alpha, clip, bounds });
                    }
                    i = j;
                    continue;
                }
                Prim::Plate { rect, style, .. } => {
                    let (data, bounds) = crate::plate::plate(*rect, style, scale, alpha, true);
                    let k = self.plates.push(data);
                    items.push(Item { draw: Draw::Plate(k), bounds, clip });
                }
                Prim::Backdrop { id, rect, style } => {
                    let style = BackdropStyle { alpha: style.alpha * alpha, ..*style };
                    self.backdrop(id, *rect, &style, scale, clip, &mut items);
                }
                Prim::Text { pos, text, style } => {
                    let gpu = (&self.device, &self.queue, &self.pipelines);
                    if let Some((tex, ink)) = crate::text::texture(&mut self.texts, self.raster.as_mut(), gpu, text, style, scale) {
                        let mut dst = texel_rect(*pos, (tex.size.0 as i32, tex.size.1 as i32), scale);
                        let (sigma, pad) = nova_paint::text_effect::support(blur, scale);
                        let max = self.device.limits().max_texture_dimension_2d;
                        let tex = if sigma > 0.0 && tex.size.0 <= max.saturating_sub(2 * pad as u32)
                            && tex.size.1 <= max.saturating_sub(2 * pad as u32)
                        {
                            let fog = self.text_fog.get_or_insert_with(|| crate::text_fog::Fog::new(&self.device));
                            let result = fog.texture(&self.device, &self.queue, &self.pipelines, &tex, sigma, pad as u32);
                            dst = dst.grown(pad);
                            result
                        } else { tex };
                        let mut data = ImageData::whole(dst, alpha);
                        if let Some(ink) = ink {
                            data.ink = ink;
                        }
                        self.image(data, tex, dst, clip, &mut items);
                    }
                }
                Prim::Icon { rect, icon, color } => {
                    // No bigger than the GPU takes, as nova-render's `IconRasterizer::px`.
                    let px = self.raster.icon_px(rect.w, scale).clamp(1, self.device.limits().max_texture_dimension_2d);
                    if let Some(tex) = self.icon(*icon, px, *color) {
                        let dst = snap_rect(*rect, scale);
                        self.image(ImageData::whole(dst, alpha), tex, dst, clip, &mut items);
                    }
                }
                Prim::Bitmap { rect, bitmap, src } => {
                    if let Some(tex) = self.bitmap(bitmap) {
                        let dst = snap_rect(*rect, scale);
                        let mut data = ImageData::whole(dst, alpha);
                        if let Some(s) = src {
                            let (w, h) = (bitmap.width as f32, bitmap.height as f32);
                            data.src = [s.x / w, s.y / h, s.w / w, s.h / h];
                        }
                        self.image(data, tex, dst, clip, &mut items);
                    }
                }
                Prim::Orb { rect, view } => {
                    let px = self.raster.orb_px((rect.w * scale as f32).round().max(1.0) as u32);
                    if let Some((tex, serial)) = self.orb(*view, px) {
                        let r = |v: f32| (f64::from(v) * scale).round() as i32;
                        let dst = Px::new(r(rect.x), r(rect.y), r(rect.w.round()), r(rect.h.round()));
                        self.image(ImageData::whole(dst, view.opacity * alpha), tex, dst, clip, &mut items);
                        seen.push(Seen { key: Key::Orb(prim.clone(), serial), alpha, clip, bounds: dst });
                    }
                    continue;
                }
                Prim::Wallpaper { id, rect, radius, look } => {
                    let (dst, px) = crate::wallpaper::preview_place(*rect, scale);
                    // No bigger than the GPU takes (T63i): baked smaller, stretched into its place.
                    let (px, shrink) = crate::wallpaper::preview_fit(px, self.device.limits().max_texture_dimension_2d);
                    let r = radius * scale as f32 * shrink;
                    let sig: Vec<u32> = [px.0 as f32, px.1 as f32, r, look.dark as u8 as f32, look.style as u8 as f32]
                        .into_iter()
                        .chain(look.colors.iter().flat_map(|c| c.premultiplied()))
                        .map(f32::to_bits)
                        .collect();
                    let tex = match self.previews.get(id.as_str()).filter(|(s, _)| *s == sig) {
                        Some((_, tex)) => tex,
                        None => {
                            let tex = self.walls.preview(&self.device, &self.queue, &self.pipelines, look, px, r);
                            self.previews.insert(id.clone(), (sig, tex.clone()), (px.0 * px.1 * 4) as usize);
                            tex
                        }
                    };
                    self.image(ImageData::whole(dst, alpha), tex, dst, clip, &mut items);
                }
                Prim::Content { window } => {
                    for (i, s) in scene.surfaces.window(*window).iter().enumerate() {
                        // Each piece of the window is a thing seen of its own.
                        self.surface(s, window.0 ^ ((i as u64) << 48), scale, clip, &mut items, &mut seen);
                    }
                    continue;
                }
                Prim::Layers(slot) => {
                    for s in scene.surfaces.layers(*slot) {
                        self.surface(&s, u64::MAX - *slot as u64, scale, clip, &mut items, &mut seen);
                    }
                    continue;
                }
                Prim::Opacity(_) | Prim::TextEffect { .. } | Prim::Clip(_) => {}
            }
            // What this prim drew, as one thing seen: its bounds are all of its instances'.
            if items.len() > start {
                let bounds = items[start..].iter().fold(Px::default(), |b, it| b.union(it.bounds));
                let key = if matches!(prim, Prim::Text { .. }) { Key::Text(prim.clone(), blur) } else { Key::Prim(prim.clone()) };
                seen.push(Seen { key, alpha, clip, bounds });
            }
        }
        (items, seen)
    }

    fn image(&mut self, data: ImageData, tex: Tex, dst: Px, clip: Option<Px>, items: &mut Vec<Item>) {
        let k = self.images.push(data);
        items.push(Item { draw: Draw::Image(k, tex.group), bounds: dst, clip });
    }

    fn backdrop(&mut self, id: &str, rect: RectF, style: &BackdropStyle, scale: f64, clip: Option<Px>, items: &mut Vec<Item>) {
        let mut pane = Pane::new(id, rect, style, scale);
        // Decided before the texture is made ready: a new one has nothing in it.
        pane.remake = !self.backdrops.still(&pane);
        let blur = self.backdrops.texture(&self.device, &self.pipelines, &pane);
        let (data, bounds) = backdrop::glass(&pane, rect, style, scale);
        let k = self.glasses.push(data);
        items.push(Item { draw: Draw::Glass(self.panes.len(), k, blur.group), bounds, clip });
        self.panes.push(pane);
    }

    #[allow(clippy::too_many_arguments)] // a surface: its pixels, whose, the scale, the clip, and the frame's two lists
    fn surface(&mut self, s: &Surface<'_>, whose: u64, scale: f64, clip: Option<Px>, items: &mut Vec<Item>, seen: &mut Vec<Seen>) {
        let dst = snap_rect(s.rect, scale);
        let group = self.pipelines.texture_group(&self.device, s.view);
        let mut data = ImageData::whole(dst, s.alpha);
        data.p0[1] = s.radius * scale as f32;
        data.p0[2] = if s.opaque { 1.0 } else { 0.0 };
        data.cut = crate::mask::data(s.mask, scale);
        let k = self.images.push(data);
        items.push(Item { draw: Draw::Image(k, group), bounds: dst, clip });
        // The circle's edge moves as the pixels stay: it is part of what is seen.
        seen.push(Seen { key: Key::Surface(whose, s.serial, s.mask), alpha: s.alpha, clip, bounds: dst });
    }

    fn icon(&mut self, icon: Icon, px: u32, color: Color) -> Option<Tex> {
        let key = (icon, px, color.to_rgba8());
        if let Some(tex) = self.icons.get(&key) {
            return tex;
        }
        let tex = self.raster.icon(icon, px, color).and_then(|p| upload(&self.device, &self.queue, &self.pipelines, &p.rgba, p.size, "nova icon"));
        let bytes = tex.as_ref().map_or(64, |t| (t.size.0 * t.size.1 * 4) as usize);
        self.icons.insert(key, tex.clone(), bytes);
        tex
    }

    fn bitmap(&mut self, bitmap: &Bitmap) -> Option<Tex> {
        if let Some(tex) = self.bitmaps.get(&bitmap.id()) {
            return tex;
        }
        let tex = upload(&self.device, &self.queue, &self.pipelines, &bitmap.rgba, (bitmap.width, bitmap.height), "nova bitmap");
        self.bitmaps.insert(bitmap.id(), tex.clone(), bitmap.rgba.len().max(64));
        tex
    }

    /// The orb's latest picture as a texture, uploaded once, and its serial.
    fn orb(&mut self, view: nova_paint::OrbView, px: u32) -> Option<(Tex, u64)> {
        let pixels = self.raster.orb(view, px)?;
        match &self.orb {
            Some(kept) if std::sync::Arc::ptr_eq(&kept.pixels, &pixels) => {}
            _ => {
                let tex = upload(&self.device, &self.queue, &self.pipelines, &pixels.rgba, pixels.size, "nova orb")?;
                let serial = self.orb.as_ref().map_or(0, |k| k.serial + 1);
                self.orb = Some(Orb { pixels, tex, serial, used: false });
            }
        }
        let kept = self.orb.as_mut()?;
        kept.used = true;
        Some((kept.tex.clone(), kept.serial))
    }
}
