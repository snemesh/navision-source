// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a test session needs of the desktop, behind a trait: pictures of
//! the screen written into the session folder, the folder shown in Files,
//! and the time. [`Nova`] and [`SystemClock`] are the real ones; tests give
//! fakes. Also how a note marks the place it is about on its picture.

use super::video::Recording;
use crate::host::{connect_on, nova, Target};
use nova_ipc::Request;
use nova_shot::{
    image as picture,
    mark::{Rgba, Shape, Width, PALETTE},
};
use std::{path::Path, time::Instant};

/// Longest side of a session's pictures: enough to see the screen, far
/// smaller than a 4K PNG.
pub const SHOT_SIZE: u32 = 1280;
/// How long a picture after a gesture waits for the screen to settle.
const SETTLE_QUIET_MS: u64 = 300;
const SETTLE_TIMEOUT_MS: u64 = 3000;

/// A picture of the active monitor and where that monitor is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    /// The monitor's frame on the desktop: x, y, width, height (logical).
    pub monitor: Option<(f64, f64, f64, f64)>,
}

/// Pictures and video are of the desktop `on` that the session started on,
/// whatever desktop the tools act on later.
pub trait Desk: Send + Sync {
    /// The active monitor of `on` as a PNG at `path` (longest side
    /// [`SHOT_SIZE`]); with `settle`, once the screen has stopped changing
    /// (or after a few seconds of changes).
    fn shoot(&self, on: &Target, path: &Path, settle: bool) -> Result<Shot, String>;
    /// Show `folder` in Files.
    fn show_folder(&self, on: &Target, folder: &Path) -> Result<(), String>;
    /// Start recording the active monitor of `on` into the folder `frames`
    /// ([`super::video`]); it ends when stopped or dropped.
    fn record(&self, on: &Target, frames: &Path) -> Result<Box<dyn Recording>, String>;
}

/// Milliseconds since the session's clock began, and the local time.
pub trait Clock: Send + Sync {
    fn ms(&self) -> u64;
    fn local(&self) -> jiff::civil::DateTime;
}

/// This desktop, through the compositor's control socket.
pub struct Nova;

impl Desk for Nova {
    fn shoot(&self, on: &Target, path: &Path, settle: bool) -> Result<Shot, String> {
        let mut c = connect_on(on)?;
        if settle {
            // A screen that keeps changing (a video) is taken as it is.
            c.wait_settled(SETTLE_QUIET_MS, SETTLE_TIMEOUT_MS).map_err(nova)?;
        }
        let active = c.outputs().map_err(nova)?.into_iter().find(|o| o.active);
        let req = Request::Screenshot {
            window: None,
            frame: false,
            region: None,
            output: active.as_ref().map(|o| o.name.clone()),
            path: Some(path.to_string_lossy().into_owned()),
            cursor: true,
            max_size: Some(SHOT_SIZE),
            save: false,
        };
        let shot = c.screenshot(&req).map_err(nova)?;
        Ok(Shot { width: shot.width, height: shot.height, monitor: active.map(|o| (o.x as f64, o.y as f64, o.width as f64, o.height as f64)) })
    }

    /// Keep the report in the desktop that was tested; never raise Files
    /// on the user's desktop as a side effect of finishing a test.
    fn show_folder(&self, on: &Target, folder: &Path) -> Result<(), String> {
        connect_on(on)?.act(&Request::OpenFolder { path: folder.to_string_lossy().into_owned() }).map_err(nova)
    }

    fn record(&self, on: &Target, frames: &Path) -> Result<Box<dyn Recording>, String> {
        let mut c = connect_on(on)?;
        let active = c.outputs().map_err(nova)?.into_iter().find(|o| o.active).map(|o| o.name);
        let req = Request::Record {
            output: active,
            region: None,
            fps_max: nova_ipc::DEFAULT_RECORD_FPS,
            max_size: SHOT_SIZE,
            path: frames.to_string_lossy().into_owned(),
            detach: false,
            video: None,
        };
        let id = c.record(&req).map_err(nova)?;
        Ok(Box::new(NovaRecording { client: c, id }))
    }
}

/// A recording of the compositor, on a connection of its own: if this
/// process goes, the connection closes and the recording ends with it.
struct NovaRecording {
    client: nova_ipc::Client,
    id: u64,
}

impl Recording for NovaRecording {
    fn stop(mut self: Box<Self>) -> Result<nova_ipc::Recorded, String> {
        self.client.stop_recording(self.id).map_err(nova)
    }
}

/// The monotonic clock from when it was made, and the local time.
pub struct SystemClock(Instant);

impl SystemClock {
    pub fn new() -> Self {
        Self(Instant::now())
    }
}

impl Clock for SystemClock {
    fn ms(&self) -> u64 {
        self.0.elapsed().as_millis() as u64
    }

    fn local(&self) -> jiff::civil::DateTime {
        nova_time::local_now()
    }
}

/// Desktop point `at` in the pixels of `shot`; `None` off its monitor.
pub fn to_picture(shot: &Shot, at: (f64, f64)) -> Option<(f32, f32)> {
    let (mx, my, mw, mh) = shot.monitor?;
    let (x, y) = (at.0 - mx, at.1 - my);
    (mw > 0.0 && mh > 0.0 && (0.0..=mw).contains(&x) && (0.0..=mh).contains(&y)).then(|| ((x * shot.width as f64 / mw) as f32, (y * shot.height as f64 / mh) as f32))
}

/// What a note draws at picture point `p` of a `w`×`h` picture: a red
/// box around it and an arrow to it from the roomier side.
pub fn note_marks(p: (f32, f32), w: u32, h: u32) -> Vec<(Shape, Rgba, Width)> {
    let unit = (w.max(h) as f32 / 1280.0).max(0.5);
    let half = 22.0 * unit;
    let r = nova_anim::RectF::new(p.0 - half, p.1 - half, 2.0 * half, 2.0 * half);
    let dx = if p.0 < w as f32 / 2.0 { 1.0 } else { -1.0 };
    let dy = if p.1 < h as f32 / 2.0 { 1.0 } else { -1.0 };
    let tip = (p.0 + dx * half * 1.2, p.1 + dy * half * 1.2);
    let tail = (tip.0 + dx * 90.0 * unit, tip.1 + dy * 70.0 * unit);
    let red = PALETTE[0].1;
    vec![(Shape::Box(r), red, Width::Medium), (Shape::arrow(tail, tip), red, Width::Thick)]
}

/// Draw [`note_marks`] at `p` over the PNG at `path`, in place.
pub fn mark_in_place(path: &Path, p: (f32, f32)) -> Result<(), String> {
    let (w, h) = picture::png_size(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (w, h, rgba) = crate::tools::shots::draw(path, note_marks(p, w, h), false)?;
    let png = picture::encode_png(w, h, &rgba)?;
    nova_paths::file::write_atomic(path, &png).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_points_map_onto_the_picture() {
        let shot = Shot { width: 1280, height: 720, monitor: Some((1920.0, 0.0, 1920.0, 1080.0)) };
        assert_eq!(to_picture(&shot, (1920.0 + 960.0, 540.0)), Some((640.0, 360.0)));
        assert_eq!(to_picture(&shot, (100.0, 100.0)), None, "on the other monitor");
        assert_eq!(to_picture(&Shot { monitor: None, ..shot }, (1.0, 1.0)), None);
    }

    #[test]
    fn the_arrow_comes_from_the_roomier_side() {
        let marks = note_marks((100.0, 600.0), 1280, 720);
        let Shape::Arrow { from, to, .. } = marks[1].0 else { panic!("{marks:?}") };
        assert!(from.0 > to.0 && from.1 < to.1, "from the upper right: {from:?} → {to:?}");
        assert!(matches!(marks[0].0, Shape::Box(r) if r.x < 100.0 && r.x + r.w > 100.0));
    }

    #[test]
    fn a_mark_is_drawn_into_the_picture() {
        let dir = std::env::temp_dir().join(format!("nova-mcp-desk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("n.png");
        let blank = vec![255u8; 320 * 180 * 4];
        std::fs::write(&path, picture::encode_png(320, 180, &blank).unwrap()).unwrap();
        mark_in_place(&path, (160.0, 90.0)).unwrap();
        let img = picture::load_png(&path).unwrap();
        assert_eq!((img.width, img.height), (320, 180));
        assert!(img.rgba.chunks(4).any(|p| p[0] > 150 && p[1] < 100), "something red was drawn");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
