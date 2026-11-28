// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The picture's pixels on screen: the part in view, made at the screen's
//! resolution on a worker by its [`Art`](crate::load::Art) (Lanczos for a
//! photo, a PDF page drawn afresh), so a 50 megapixel photo costs the GPU
//! no more than the window. Until new ones
//! come (a zoom, a resize, a scroll past what was made), the last ones
//! stand in, moved and stretched. Zoomed in, they reach a little past
//! what is shown, so a short scroll needs none.

use crate::{load::Picture, view::View};
use nova_anim::RectF;
use nova_app::worker::{Order, Worker};
use nova_app::{Bitmap, Waker};

/// How far past what is shown the pixels reach when zoomed, screen px.
const REACH_PX: f32 = 512.0;

/// What a bitmap is of: a part of which picture at how many pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Key {
    picture: usize,
    region: RectF,
    px: (u32, u32),
}

struct Job {
    key: Key,
    picture: Picture,
}

pub struct Pixels {
    shown: Option<(Key, Bitmap)>,
    making: Option<Key>,
    worker: Worker<Job, (Key, Bitmap)>,
}

impl Pixels {
    pub fn new(waker: Waker) -> Self {
        let worker = Worker::new("nova-view-pixels", Order::Latest, waker, |job: Job| {
            let k = job.key;
            let r = nova_image::Region { x: k.region.x as f64, y: k.region.y as f64, w: k.region.w as f64, h: k.region.h as f64 };
            // A part that cannot be drawn shows as paper, not as the last one.
            let px = job.picture.art.part(r, k.px.0, k.px.1).unwrap_or_else(|| vec![255; k.px.0 as usize * k.px.1 as usize * 4]);
            (k, Bitmap::new(k.px.0, k.px.1, px))
        });
        Self { shown: None, making: None, worker }
    }

    /// Pixels made for another picture go: none stand in for the next.
    pub fn forget(&mut self) {
        (self.shown, self.making) = (None, None);
    }

    /// The bitmap for `view` of `picture` (numbered `id`, so another one
    /// never stands in) at `scale`: where it goes in the window and which
    /// part of it; new ones asked for when these are not sharp for it.
    pub fn frame(&mut self, id: usize, picture: &Picture, view: &View, scale: f64) -> Option<(RectF, Bitmap, RectF)> {
        for (key, bitmap) in self.worker.answers() {
            if key.picture == id {
                if self.making == Some(key) {
                    self.making = None;
                }
                self.shown = Some((key, bitmap));
            }
        }
        let kp = view.k * scale as f32;
        let sharp = |k: &Key| k.picture == id && covers(k.region, view.region) && (k.px.0 as f32 / k.region.w / kp - 1.0).abs() < 0.01;
        if !self.shown.as_ref().is_some_and(|(k, _)| sharp(k)) && !self.making.as_ref().is_some_and(sharp) {
            let key = wanted(id, view, kp);
            self.making = Some(key);
            self.worker.push(Job { key, picture: picture.clone() });
        }
        let (key, bitmap) = self.shown.as_ref().filter(|(k, _)| k.picture == id)?;
        let part = intersect(key.region, view.region)?;
        let (sx, sy) = (key.px.0 as f32 / key.region.w, key.px.1 as f32 / key.region.h);
        let src = RectF::new((part.x - key.region.x) * sx, (part.y - key.region.y) * sy, part.w * sx, part.h * sy);
        Some((view.window_rect(part), bitmap.clone(), src))
    }

    /// New pixels are on their way.
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.making.is_some()
    }
}

/// The pixels `view` wants: what is shown (a little more when zoomed) at
/// `kp` screen px per picture pixel.
fn wanted(picture: usize, view: &View, kp: f32) -> Key {
    let whole = RectF::new(0.0, 0.0, view.size.0, view.size.1);
    let region = if view.zoomed() {
        let m = REACH_PX / kp;
        let grown = RectF::new(view.region.x - m, view.region.y - m, view.region.w + 2.0 * m, view.region.h + 2.0 * m);
        intersect(grown, whole).unwrap_or(view.region)
    } else {
        view.region
    };
    Key { picture, region, px: ((region.w * kp).round().max(1.0) as u32, (region.h * kp).round().max(1.0) as u32) }
}

/// `outer` holds all of `inner` (to half a pixel).
fn covers(outer: RectF, inner: RectF) -> bool {
    inner.x >= outer.x - 0.5 && inner.y >= outer.y - 0.5 && inner.x + inner.w <= outer.x + outer.w + 0.5 && inner.y + inner.h <= outer.y + outer.h + 0.5
}

fn intersect(a: RectF, b: RectF) -> Option<RectF> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    (x1 > x0 && y1 > y0).then(|| RectF::new(x0, y0, x1 - x0, y1 - y0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::Zoom;
    use std::sync::Arc;

    #[test]
    fn pixels_are_made_once_for_a_view_and_stand_in_until_the_next() {
        let art = Arc::new(crate::load::Raster { width: 400, height: 200, rgba: vec![255; 400 * 200 * 4] });
        let picture = Picture { width: 400, height: 200, art, bytes: 0, pages: None };
        let mut pixels = Pixels::new(Arc::new(|| {}));
        let room = RectF::new(0.0, 0.0, 200.0, 200.0);
        let fit = View::show(room, (400, 200), None, 2.0);
        assert!(pixels.frame(1, &picture, &fit, 2.0).is_none(), "nothing until made");
        assert!(pixels.busy());
        let wait = |p: &mut Pixels, v: &View| {
            for _ in 0..500 {
                if let Some(got) = p.frame(1, &picture, v, 2.0).filter(|_| !p.busy()) {
                    return got;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("no pixels");
        };
        let (rect, bitmap, src) = wait(&mut pixels, &fit);
        assert_eq!((bitmap.width, bitmap.height), (400, 200), "the window's size at scale 2");
        assert_eq!((rect, src), (fit.rect, RectF::new(0.0, 0.0, 400.0, 200.0)));
        // Zoomed in: the old ones stand in, stretched, until new ones come.
        let z = View::show(room, (400, 200), Some(Zoom { k: 2.0, center: (100.0, 100.0) }), 2.0);
        let (stand_in, old, _) = pixels.frame(1, &picture, &z, 2.0).unwrap();
        assert!(old == bitmap && stand_in == z.rect && pixels.busy());
        let (_, new, _) = wait(&mut pixels, &z);
        assert!(new != bitmap && new.height == 800, "{new:?}: the whole height at 4 px per pixel");
        // Another picture: these never stand in for it.
        pixels.forget();
        assert!(pixels.frame(2, &picture, &fit, 2.0).is_none());
    }
}
