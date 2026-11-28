// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a screenshot lies on the desktop: logical desktop pixels (the
//! space of `area`, window frames and monitors) turned into the picture's
//! own pixels, whatever size the picture came at.

use nova_anim::RectF;
use nova_ipc::{Frame, OutputInfo, Request, WindowInfo};
use nova_shot::Image;

/// What part of the desktop a picture shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Place {
    /// The picture covers this part exactly: an area, a monitor, a window
    /// without NovaOS's frame.
    Covers(Frame),
    /// A window with its frame and shadow: the frame is the opaque body
    /// the shadow lies around ([`opaque_box`]).
    Framed(Frame),
    /// Not known (NovaOS did not say): only pixels of the picture work.
    Unknown,
}

/// Logical desktop pixels → pixels of one picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Map {
    from: (f32, f32),
    to: (f32, f32),
    k: (f32, f32),
    size: (f32, f32),
}

impl Map {
    /// For `img`, which shows `place`; `None` when that cannot be told.
    pub(super) fn of(place: Place, img: &Image) -> Option<Map> {
        let size = (img.width as f32, img.height as f32);
        let onto = |src: Frame, at: RectF| {
            (src.w > 0.0 && src.h > 0.0).then(|| Map { from: (src.x, src.y), to: (at.x, at.y), k: (at.w / src.w, at.h / src.h), size })
        };
        match place {
            Place::Covers(f) => onto(f, img.rect()),
            Place::Framed(f) => onto(f, opaque_box(img)?),
            Place::Unknown => None,
        }
    }

    /// Picture pixels per logical pixel, across.
    pub(super) fn scale(&self) -> f32 {
        self.k.0
    }

    /// `r` (logical desktop pixels) in the picture's pixels, cut to it;
    /// `None` when it lies outside.
    pub(super) fn rect(&self, r: Frame) -> Option<RectF> {
        let x0 = (self.to.0 + (r.x - self.from.0) * self.k.0).max(0.0);
        let y0 = (self.to.1 + (r.y - self.from.1) * self.k.1).max(0.0);
        let x1 = (self.to.0 + (r.x + r.w - self.from.0) * self.k.0).min(self.size.0);
        let y1 = (self.to.1 + (r.y + r.h - self.from.1) * self.k.1).min(self.size.1);
        (x1 > x0 && y1 > y0).then(|| RectF::new(x0, y0, x1 - x0, y1 - y0))
    }
}

/// The smallest rectangle holding every fully opaque pixel: a framed
/// window's body, its soft shadow and rounded corners left out (a row
/// through the middle of the window is opaque from edge to edge).
pub(super) fn opaque_box(img: &Image) -> Option<RectF> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..img.height {
        for x in 0..img.width {
            if img.pixel(x, y)[3] == 255 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    (x1 > x0 && y1 > y0).then(|| RectF::new(x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32))
}

/// What `req` (a [`Request::Screenshot`]) shows, from what NovaOS says of
/// its monitors and windows.
pub(super) fn of(req: &Request, outputs: &[OutputInfo], windows: &[WindowInfo]) -> Place {
    let Request::Screenshot { window, frame, region, output, .. } = req else { return Place::Unknown };
    if let Some(id) = window {
        return match windows.iter().find(|w| w.id == *id) {
            Some(w) if *frame => Place::Framed(w.frame),
            Some(w) => Place::Covers(w.content.unwrap_or(w.frame)),
            None => Place::Unknown,
        };
    }
    let screen = |o: &OutputInfo| Frame { x: o.x, y: o.y, w: o.width, h: o.height };
    let named = |name: &str| outputs.iter().find(|o| o.name == name).map(screen);
    match (region, output.as_deref()) {
        // Cut to the monitor it is on, as the compositor cuts it: the
        // named one, else the one under its middle.
        (Some(r), named_one) => {
            let middle = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            let under = || outputs.iter().map(screen).find(|s| middle.0 >= s.x && middle.0 < s.x + s.w && middle.1 >= s.y && middle.1 < s.y + s.h);
            let on = named_one.and_then(named).or_else(under);
            Place::Covers(on.and_then(|s| cut(*r, s)).unwrap_or(*r))
        }
        (None, Some(name)) => named(name).map_or(Place::Unknown, Place::Covers),
        (None, None) => outputs.iter().find(|o| o.active).map(screen).map_or(Place::Unknown, Place::Covers),
    }
}

fn cut(a: Frame, b: Frame) -> Option<Frame> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    (x1 > x0 && y1 > y0).then_some(Frame { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(x: f32, y: f32, w: f32, h: f32) -> Frame {
        Frame { x, y, w, h }
    }

    fn picture(w: u32, h: u32) -> Image {
        Image { width: w, height: h, rgba: vec![0; (w * h * 4) as usize] }
    }

    fn output(name: &str, frame: Frame, active: bool) -> OutputInfo {
        serde_json::from_value(serde_json::json!({
            "name": name, "width": frame.w, "height": frame.h, "scale": 2.0, "refresh_mhz": 60000,
            "work_area": { "x": frame.x, "y": frame.y, "w": frame.w, "h": frame.h }, "x": frame.x, "y": frame.y, "active": active,
        }))
        .expect("an output")
    }

    fn shot(window: Option<u64>, frame: bool, region: Option<Frame>, output: Option<&str>) -> Request {
        Request::Screenshot { window, frame, region, output: output.map(String::from), path: None, cursor: false, max_size: None, save: false }
    }

    #[test]
    fn an_area_maps_onto_the_picture_at_its_scale() {
        // A 200×100 area at (1000, 500), taken at scale 2: 400×200 pixels.
        let map = Map::of(Place::Covers(f(1000.0, 500.0, 200.0, 100.0)), &picture(400, 200)).unwrap();
        assert_eq!(map.scale(), 2.0);
        assert_eq!(map.rect(f(1010.0, 520.0, 50.0, 10.0)), Some(RectF::new(20.0, 40.0, 100.0, 20.0)));
        // Cut to the picture; wholly outside: nothing.
        assert_eq!(map.rect(f(1150.0, 450.0, 100.0, 100.0)), Some(RectF::new(300.0, 0.0, 100.0, 100.0)));
        assert_eq!(map.rect(f(0.0, 0.0, 10.0, 10.0)), None);
    }

    #[test]
    fn a_framed_window_maps_onto_its_opaque_body() {
        // A 100×50 window in a 140×100 picture at scale 1: body at (20, 10), shadow around.
        let mut img = picture(140, 100);
        for y in 10..60 {
            for x in 20..120 {
                let i = ((y * 140 + x) * 4) as usize;
                img.rgba[i..i + 4].copy_from_slice(&[9, 9, 9, 255]);
            }
        }
        img.rgba[3] = 120; // a shadow pixel, half opaque: not the body
        assert_eq!(opaque_box(&img), Some(RectF::new(20.0, 10.0, 100.0, 50.0)));
        let map = Map::of(Place::Framed(f(300.0, 200.0, 100.0, 50.0)), &img).unwrap();
        assert_eq!(map.rect(f(310.0, 200.0, 20.0, 5.0)), Some(RectF::new(30.0, 10.0, 20.0, 5.0)));
        assert_eq!(Map::of(Place::Framed(f(0.0, 0.0, 1.0, 1.0)), &picture(4, 4)), None, "nothing opaque: not known");
        assert_eq!(Map::of(Place::Unknown, &img), None);
    }

    #[test]
    fn what_a_screenshot_shows_comes_from_monitors_and_windows() {
        let outs = [output("DP-1", f(0.0, 0.0, 1920.0, 1080.0), false), output("HDMI-A-1", f(1920.0, 0.0, 1280.0, 720.0), true)];
        assert_eq!(of(&shot(None, false, None, None), &outs, &[]), Place::Covers(f(1920.0, 0.0, 1280.0, 720.0)), "the active monitor");
        assert_eq!(of(&shot(None, false, None, Some("DP-1")), &outs, &[]), Place::Covers(f(0.0, 0.0, 1920.0, 1080.0)));
        assert_eq!(of(&shot(None, false, None, Some("NOPE")), &outs, &[]), Place::Unknown);
        // An area across two monitors is cut to the one under its middle.
        let across = f(1800.0, 100.0, 400.0, 100.0);
        assert_eq!(of(&shot(None, false, Some(across), None), &outs, &[]), Place::Covers(f(1920.0, 100.0, 280.0, 100.0)));
        assert_eq!(of(&shot(None, false, Some(across), Some("DP-1")), &outs, &[]), Place::Covers(f(1800.0, 100.0, 120.0, 100.0)));
        let win: WindowInfo = serde_json::from_value(serde_json::json!({
            "id": 7, "title": "t", "app_id": "a", "workspace": 1, "frame": { "x": 10.0, "y": 20.0, "w": 300.0, "h": 200.0 },
            "focused": true, "maximized": false, "builtin": false, "content": { "x": 10.0, "y": 52.0, "w": 300.0, "h": 168.0 },
        }))
        .expect("a window");
        let wins = [win];
        assert_eq!(of(&shot(Some(7), true, None, None), &outs, &wins), Place::Framed(f(10.0, 20.0, 300.0, 200.0)));
        assert_eq!(of(&shot(Some(7), false, None, None), &outs, &wins), Place::Covers(f(10.0, 52.0, 300.0, 168.0)));
        assert_eq!(of(&shot(Some(8), false, None, None), &outs, &wins), Place::Unknown);
    }
}
