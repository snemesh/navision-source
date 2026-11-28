// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Zooming into the picture and moving about it: ⌘+ and ⌘− by steps (out
//! past fitted, to leave room around it for marks), ⌘0 fits it, ⌘1 shows
//! its own pixels; Ctrl with the wheel zooms where the pointer is; the
//! wheel and the middle button move a zoomed picture.

use crate::{
    view::{Zoom, MAX_ZOOM, MIN_OUT},
    window::ShotWindow,
};

/// The zooms ⌘+ and ⌘− step through (logical px per picture pixel).
const STEPS: [f32; 12] = [0.1, 0.25, 0.33, 0.5, 0.67, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, MAX_ZOOM];

impl ShotWindow {
    /// Zoom by `factor`, the picture's point under `pos` staying under it
    /// (the middle of the room without one).
    pub(crate) fn zoom_by(&mut self, factor: f32, pos: Option<(f32, f32)>) {
        let Some(v) = self.view else { return };
        self.zoom_to(v.k * factor, pos);
    }

    /// ⌘+ (`up`) or ⌘−: the next zoom of [`STEPS`], stopping at fitted
    /// on the way past it.
    pub(crate) fn zoom_step(&mut self, up: bool) {
        let Some(v) = self.view else { return };
        let (low, high) = (v.fit * MIN_OUT, MAX_ZOOM.max(v.fit));
        let next = if up {
            let next = STEPS.iter().copied().find(|s| *s > v.k * 1.01).unwrap_or(high);
            if v.k < v.fit * 0.999 { next.min(v.fit) } else { next }
        } else {
            let next = STEPS.iter().rev().copied().find(|s| *s < v.k * 0.99).unwrap_or(low);
            if v.k > v.fit * 1.001 { next.max(v.fit) } else { next }
        };
        self.zoom_to(next, None);
    }

    /// ⌘0: as large as the room lets the picture be.
    pub(crate) fn zoom_fit(&mut self) {
        self.zoom = None;
        self.say("По размеру окна");
    }

    /// Zoom to `k` (kept between half the fitted size and the closest),
    /// keeping the picture's point under `pos` there; says how close it is now.
    pub(crate) fn zoom_to(&mut self, k: f32, pos: Option<(f32, f32)>) {
        let Some(v) = self.view else { return };
        let k = k.clamp(v.fit * MIN_OUT, MAX_ZOOM.max(v.fit));
        let middle = (v.room.x + v.room.w / 2.0, v.room.y + v.room.h / 2.0);
        let at = pos.unwrap_or(middle);
        let p = v.to_picture(at);
        self.zoom = ((k / v.fit - 1.0).abs() > 0.001).then(|| Zoom { k, center: (p.0 + (middle.0 - at.0) / k, p.1 + (middle.1 - at.1) / k) });
        let shown = if self.zoom.is_some() { format!("{} %", (k * 100.0).round()) } else { "По размеру окна".into() };
        self.say(shown);
    }

    /// Move a zoomed picture by `(dx, dy)` logical px (the wheel's way).
    pub(crate) fn pan(&mut self, dx: f32, dy: f32) -> bool {
        let Some(z) = self.zoom.as_mut() else { return false };
        z.center = (z.center.0 + dx / z.k, z.center.1 + dy / z.k);
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::window::tests::{draw, window};

    #[test]
    fn zoom_steps_keep_the_point_and_scroll_within_the_picture() {
        let (mut w, path) = window();
        draw(&mut w);
        let fit = w.view.unwrap();
        assert!(!fit.zoomed());
        // Ctrl+wheel at a point of the picture: it stays under the pointer.
        let at = (fit.rect.x + fit.rect.w * 0.25, fit.rect.y + fit.rect.h * 0.25);
        let p = fit.to_picture(at);
        w.zoom_by(3.0, Some(at));
        draw(&mut w);
        let z = w.view.unwrap();
        assert!(z.zoomed() && (z.k - fit.k * 3.0).abs() < 1e-4);
        let q = z.to_picture(at);
        assert!((q.0 - p.0).abs() < 0.5 && (q.1 - p.1).abs() < 0.5, "{p:?} → {q:?}");
        // Scrolled far past the edge: the picture's corner, no further.
        assert!(w.pan(-100_000.0, -100_000.0));
        draw(&mut w);
        let corner = w.view.unwrap();
        assert_eq!((corner.region.x, corner.region.y), (0.0, 0.0));
        w.pan(30.0, 0.0);
        draw(&mut w);
        assert!(w.view.unwrap().region.x > 0.0, "back from the edge at once");
        // Steps out stop at fitted on the way, a fitted picture does not
        // scroll, and further out the picture shrinks to half with room around.
        let mut seen_fit = false;
        for _ in 0..20 {
            w.zoom_step(false);
            draw(&mut w);
            seen_fit |= w.view.unwrap() == fit && w.zoom.is_none() && !w.pan(10.0, 10.0);
        }
        assert!(seen_fit);
        let out = w.view.unwrap();
        assert!((out.k - fit.k * crate::view::MIN_OUT).abs() < 1e-4 && out.rect.w < fit.rect.w, "{out:?}");
        assert!(w.zoom.is_some(), "kept smaller than it fits");
        w.zoom_step(true);
        draw(&mut w);
        assert!(w.view.unwrap().k > out.k);
        w.zoom_fit();
        draw(&mut w);
        assert_eq!(w.view.unwrap(), fit);
        w.zoom_step(true);
        draw(&mut w);
        assert!(w.view.unwrap().k > fit.k);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
