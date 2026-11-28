// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window's pixels of the picture and of each mark, made at the
//! screen's resolution and kept until they change: a drag redraws one
//! mark, a resize the picture (off the main thread). Where the picture is
//! transparent, its pixels show a checkerboard ([`checker`]); where the
//! canvas grew past it, the backdrop. Spotlights are one dim layer over the
//! picture with their holes cut, made again only when they or the view change.

use crate::{checker, view::View};
use nova_anim::RectF;
use nova_app::{Bitmap, Waker};
use nova_shot::{geom::intersect, raster::draw_mark, Document, Fonts, Image, Mark, Xf};
use std::{
    collections::HashMap,
    sync::{mpsc, Arc},
};

/// What the picture's pixels on screen are of: a part of it at a size.
#[derive(Debug, Clone, Copy, PartialEq)]
struct PicKey {
    region: RectF,
    px: (u32, u32),
    /// Pixels per picture pixel they were made for.
    kp: f32,
    /// The checkerboard behind transparency: its squares in these pixels, its greys.
    cell: f32,
    greys: [u8; 2],
}

/// The picture's pixels made on a thread, and what they are of.
type Made = (PicKey, Bitmap);

/// A mark's pixels, for one revision of it, one view and one clip.
struct Drawn {
    rev: u64,
    view: (View, u64, RectF),
    rect: RectF,
    bitmap: Option<Bitmap>,
}

/// The spotlights' layer: for these holes (picture px), this view and scale.
type SpotKey = (Vec<RectF>, View, u64);

pub struct Layers {
    picture: Option<(PicKey, Bitmap)>,
    spot: Option<(SpotKey, Bitmap)>,
    making: Option<PicKey>,
    made: (mpsc::Sender<Made>, mpsc::Receiver<Made>),
    marks: HashMap<u64, Drawn>,
}

impl Default for Layers {
    fn default() -> Self {
        Self { picture: None, spot: None, making: None, made: mpsc::channel(), marks: HashMap::new() }
    }
}

impl Layers {
    /// The picture's pixels for `view` at `scale`, where they go and
    /// which part of them: made on a thread when the view needs others
    /// (the last ones stand in, moved and stretched, until they are
    /// there); the very first ones right away. Zoomed in, they reach a
    /// little past what is shown, so a scroll needs no new ones at once.
    /// `dark`: the window's theme, for the checkerboard's greys.
    pub fn picture(&mut self, image: &Arc<Image>, backdrop: [u8; 4], view: &View, scale: f64, dark: bool, waker: &Waker) -> Option<(RectF, Bitmap, RectF)> {
        while let Ok((key, bitmap)) = self.made.1.try_recv() {
            if self.making == Some(key) {
                self.making = None;
                self.picture = Some((key, bitmap));
            }
        }
        let kp = view.k * scale as f32;
        let (cell, greys) = (checker::CELL * scale as f32, checker::greys(dark));
        let sharp = |k: &PicKey| covers(k.region, view.region) && (k.kp / kp - 1.0).abs() < 1e-4 && k.cell == cell && k.greys == greys;
        if !self.picture.as_ref().is_some_and(|(k, _)| sharp(k)) && !self.making.as_ref().is_some_and(sharp) {
            let key = PicKey { cell, greys, ..wanted(view, kp) };
            if self.picture.is_none() {
                self.picture = Some((key, shrunk(image.as_ref(), backdrop, key)));
            } else {
                self.making = Some(key);
                let (picture, sender, waker) = (image.clone(), self.made.0.clone(), waker.clone());
                let job = nova_app::jobs::Job::start(&waker);
                let spawned = std::thread::Builder::new().name("nova-shot-view".into()).spawn(move || {
                    let _ = sender.send((key, shrunk(&picture, backdrop, key)));
                    waker();
                    drop(job);
                });
                if spawned.is_err() {
                    self.picture = Some((key, shrunk(image.as_ref(), backdrop, key)));
                    self.making = None;
                }
            }
        }
        let (key, bitmap) = self.picture.as_ref()?;
        let part = intersect(key.region, view.region)?;
        let (sx, sy) = (key.px.0 as f32 / key.region.w.max(1.0), key.px.1 as f32 / key.region.h.max(1.0));
        let src = RectF::new((part.x - key.region.x) * sx, (part.y - key.region.y) * sy, part.w * sx, part.h * sy);
        Some((view.window_rect(part), bitmap.clone(), src))
    }

    /// A mark's pixels and where they go (logical px), clipped to `clip`
    /// (the picture on screen, the stage for a mark being drawn past it);
    /// drawn again only when the mark, the view or the clip changed.
    pub fn mark(&mut self, m: &Mark, doc: &Document, view: &View, clip: RectF, scale: f64) -> Option<(RectF, Bitmap)> {
        let key = (*view, scale.to_bits(), clip);
        if let Some(d) = self.marks.get(&m.id).filter(|d| d.rev == m.rev && d.view == key) {
            return d.bitmap.clone().map(|b| (d.rect, b));
        }
        let rect = intersect(view.window_rect(m.bounds(doc.unit)), clip).map(|r| snap(r, scale));
        let bitmap = rect.and_then(|rect| draw(m, doc, view, rect, scale));
        let rect = rect.unwrap_or_default();
        self.marks.insert(m.id, Drawn { rev: m.rev, view: key, rect, bitmap: bitmap.clone() });
        bitmap.map(|b| (rect, b))
    }

    /// The dim layer of spotlights `holes` (picture px) over the picture on
    /// screen and where it goes; none without spotlights.
    pub fn spotlight(&mut self, holes: &[RectF], unit: f32, view: &View, scale: f64) -> Option<(RectF, Bitmap)> {
        if holes.is_empty() {
            self.spot = None;
            return None;
        }
        let key = (holes.to_vec(), *view, scale.to_bits());
        if self.spot.as_ref().is_none_or(|(k, _)| *k != key) {
            let s = scale as f32;
            let (w, h) = ((view.rect.w * s).round() as u32, (view.rect.h * s).round() as u32);
            let on_screen: Vec<RectF> = holes
                .iter()
                .map(|r| {
                    let r = view.window_rect(*r);
                    RectF::new((r.x - view.rect.x) * s, (r.y - view.rect.y) * s, r.w * s, r.h * s)
                })
                .collect();
            let radius = nova_shot::export::SPOT_RADIUS * unit * view.k * s;
            let pm = nova_shot::raster::spotlight(w, h, &on_screen, radius)?;
            self.spot = Some((key, Bitmap::new(pm.width(), pm.height(), pm.take())));
        }
        self.spot.as_ref().map(|(_, b)| (view.rect, b.clone()))
    }

    /// Forget the marks that are gone.
    pub fn keep_only(&mut self, marks: &[Mark]) {
        self.marks.retain(|id, _| marks.iter().any(|m| m.id == *id));
    }
}

/// Pixels farther past what is shown, zoomed in: at most this many each way.
const REACH_PX: f32 = 512.0;

/// The pixels to make for `view`, `kp` of them per picture pixel: what is
/// shown, and zoomed in a quarter of it more each way (on the picture).
fn wanted(view: &View, kp: f32) -> PicKey {
    let region = if view.zoomed() {
        let (mx, my) = ((view.region.w / 4.0).min(REACH_PX / kp), (view.region.h / 4.0).min(REACH_PX / kp));
        let grown = RectF::new(view.region.x - mx, view.region.y - my, view.region.w + 2.0 * mx, view.region.h + 2.0 * my);
        intersect(grown, view.whole).unwrap_or(view.region)
    } else {
        view.region
    };
    PicKey { region, px: ((region.w * kp).round().max(1.0) as u32, (region.h * kp).round().max(1.0) as u32), kp, cell: checker::CELL, greys: checker::greys(false) }
}

/// `outer` holds all of `inner` (to half a pixel).
fn covers(outer: RectF, inner: RectF) -> bool {
    inner.x >= outer.x - 0.5 && inner.y >= outer.y - 0.5 && inner.x + inner.w <= outer.x + outer.w + 0.5 && inner.y + inner.h <= outer.y + outer.h + 0.5
}

/// `r` on whole physical pixels, so a mark's pixels land on the screen's.
fn snap(r: RectF, scale: f64) -> RectF {
    let s = scale as f32;
    let (x0, y0) = ((r.x * s).floor() / s, (r.y * s).floor() / s);
    let (x1, y1) = (((r.x + r.w) * s).ceil() / s, ((r.y + r.h) * s).ceil() / s);
    RectF::new(x0, y0, x1 - x0, y1 - y0)
}

fn shrunk(image: &Image, backdrop: [u8; 4], key: PicKey) -> Bitmap {
    let mut px = nova_shot::image::shrink_on(image, key.region, key.px.0, key.px.1, backdrop);
    // The board starts at the picture's corner, in these pixels.
    let (sx, sy) = (key.px.0 as f32 / key.region.w.max(1.0), key.px.1 as f32 / key.region.h.max(1.0));
    checker::under(&mut px, key.px.0, (key.region.x * sx, key.region.y * sy), key.cell, key.greys);
    Bitmap::new(key.px.0, key.px.1, px)
}

/// `m` drawn into the pixels of `rect` (logical px) on screen.
fn draw(m: &Mark, doc: &Document, view: &View, rect: RectF, scale: f64) -> Option<Bitmap> {
    let s = scale as f32;
    let (w, h) = ((rect.w * s).round().max(1.0) as u32, (rect.h * s).round().max(1.0) as u32);
    let mut pm = tiny_skia::Pixmap::new(w, h)?;
    // Picture px → window logical → these pixels.
    let k = view.k * s;
    let xf = Xf { k, dx: (view.rect.x - view.region.x * view.k - rect.x) * s, dy: (view.rect.y - view.region.y * view.k - rect.y) * s };
    let fonts = doc.fonts();
    let mut fonts = fonts.lock().unwrap_or_else(|e| e.into_inner());
    let fonts = fonts.get_or_insert_with(|| Fonts::new(doc.family()));
    draw_mark(&mut pm, m, doc.unit, xf, doc.image(), fonts);
    Some(Bitmap::new(w, h, pm.take()))
}
