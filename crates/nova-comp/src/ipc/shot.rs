// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `screenshot` on the control socket: the way scripts and System Brain's
//! agents see the screen. The capture is drawn on the render path like a
//! screencopy client's; the PNG is made on a thread of its own — at 4K
//! that takes longer than a frame — and the reply goes out once it is.

use super::{
    handlers::capture::{Shot, ShotOf},
    reply::Reply,
};
use crate::{
    screen::capture::{self, Captured, Failure, Source, Target},
    state::NovaState,
};
use nova_ipc::{Message, Screenshot};
use smithay::utils::{Physical, Size};
use nova_screenshot::pixels::{encode_png, fit};
use std::path::Path;

impl NovaState {
    /// Take `shot` for client `id`; its reply comes through the replies
    /// channel. An error is the refusal to send back now.
    pub(super) fn ipc_screenshot(&mut self, id: u64, shot: Shot) -> Result<(), String> {
        let replies = self.ipc.replies.clone().ok_or("screenshots are unavailable")?;
        let source = self.shot_source(&shot.of)?;
        let area = self.shot_area(&shot.of);
        let (path, max_size) = (shot.path, shot.max_size);
        // Kept as the user's: their folder, a name like theirs.
        let save = shot.save.then(|| (crate::screen::shot::files::folder(self.settings.screenshots().folder.as_deref()), crate::screen::shot::files::base_name(nova_time::local_now(), None)));
        self.capture(capture::Request {
            source,
            cursor: shot.cursor,
            pointer: None,
            wait_damage: false,
            session: None,
            size: None,
            target: Target::Memory,
            owner: None,
            done: Box::new(move |state, result| match result {
                Ok(Captured { size, pixels: Some(rgba), .. }) => {
                    // A panic in the encoder drops it unsent: the client gets an error.
                    let reply = Reply::new(replies, id, "screenshot");
                    let spawned = nova_panic::spawn("nova-screenshot", move || {
                        reply.send(with_area(
                            match &save {
                                Some((dir, base)) => saved_reply(size, &rgba, dir, base, max_size),
                                None => png_reply(size, &rgba, path.as_deref(), max_size),
                            },
                            area,
                        ));
                    });
                    if let Err(err) = spawned {
                        state.ipc_reply(id, Message::Error { message: format!("screenshot: {err}") });
                    }
                }
                Ok(_) => state.ipc_reply(id, Message::Error { message: "screenshot: no pixels".into() }),
                Err(why) => state.ipc_reply(id, Message::Error { message: format!("screenshot failed: {}", failure(why)) }),
            }),
        });
        Ok(())
    }

    /// What test monitor `output` shows, read back by the backend
    /// ([`crate::backend::Backend::read_back`]), as a PNG at `path` for
    /// client `id`. An error is the refusal to send back now.
    pub(super) fn ipc_scanout(&mut self, id: u64, output: nova_core::OutputId, path: std::path::PathBuf) -> Result<(), String> {
        let replies = self.ipc.replies.clone().ok_or("screenshots are unavailable")?;
        let backend = self.backend.clone().ok_or("no output backend")?;
        backend.read_back(self, output, Box::new(move |state, result| match result {
            Ok((size, rgba)) => {
                let reply = Reply::new(replies, id, "scanout");
                let spawned = nova_panic::spawn("nova-scanout", move || reply.send(png_reply(size, &rgba, Some(&path), None)));
                if let Err(err) = spawned {
                    state.ipc_reply(id, Message::Error { message: format!("scanout: {err}") });
                }
            }
            Err(why) => state.ipc_reply(id, Message::Error { message: format!("scanout: {why}") }),
        }))
    }

    /// The part of the desktop a picture of `of` shows, logical pixels
    /// ([`nova_ipc::Screenshot::area`]): a monitor, a region cut to its
    /// monitor, a window's content as the client draws it, or with its
    /// frame the picture with the shadow's room. `None` for a window that
    /// is not on screen.
    pub(crate) fn shot_area(&self, of: &ShotOf) -> Option<nova_ipc::Frame> {
        let rect = match *of {
            ShotOf::Output(output) => self.wm.screen(output),
            ShotOf::Region(output, f) => clip(nova_core::Rect::new(f.x, f.y, f.w, f.h), self.wm.screen(output))?,
            ShotOf::Window { id, framed: true } => {
                let f = crate::render::framed(self, id, true)?;
                nova_core::Rect::new(f.origin.0 as f32, f.origin.1 as f32, f.size.0, f.size.1)
            }
            ShotOf::Window { id, framed: false } => match self.wm.window(id) {
                Some(w) => {
                    let g = self.wm.space().element_geometry(w)?;
                    nova_core::Rect::new(g.loc.x as f32, g.loc.y as f32, g.size.w as f32, g.size.h as f32)
                }
                // A built-in window: the part of its output it covers.
                None => {
                    let d = self.wm.desktop();
                    let output = d.window(id)?.output;
                    clip(d.frame(id)?, self.wm.screen(output))?
                }
            },
        };
        Some(nova_ipc::Frame { x: rect.x, y: rect.y, w: rect.w, h: rect.h })
    }

    /// What `of` is on its output now. Refused rather than left waiting:
    /// a window that cannot be drawn now (the session is locked, it has
    /// not shown anything yet), a region off the output.
    pub(crate) fn shot_source(&self, of: &ShotOf) -> Result<Source, String> {
        let source = match *of {
            ShotOf::Output(output) => {
                self.capture_output(output).map_err(|_| "no output to capture".to_string())?;
                Source::Output { output, region: None }
            }
            ShotOf::Region(output, f) => {
                let (size, scale) = self.capture_output(output).map_err(|_| "no output to capture".to_string())?;
                let s = self.wm.screen(output);
                let local = ((f.x - s.x) as f64, (f.y - s.y) as f64, f.w as f64, f.h as f64);
                let region = capture::physical_region(local, scale, size);
                Source::Output { output, region: Some(region.ok_or("the region is off the screen")?) }
            }
            ShotOf::Window { .. } if self.lock.hides_desktop() => return Err("the session is locked: only the screen can be captured".into()),
            ShotOf::Window { id, framed: false } => Source::Window(id),
            ShotOf::Window { id, framed: true } => Source::Framed { window: id, shadow: true },
        };
        match self.capture_shown(&source) {
            Ok(true) => Ok(source),
            Ok(false) => Err("the window shows nothing yet".into()),
            Err(why) => Err(failure(why).into()),
        }
    }
}

/// `r` cut to `bounds`; `None` when nothing of it is inside.
fn clip(r: nova_core::Rect, bounds: nova_core::Rect) -> Option<nova_core::Rect> {
    let (x0, y0) = (r.x.max(bounds.x), r.y.max(bounds.y));
    let (x1, y1) = ((r.x + r.w).min(bounds.x + bounds.w), (r.y + r.h).min(bounds.y + bounds.h));
    (x1 > x0 && y1 > y0).then(|| nova_core::Rect::new(x0, y0, x1 - x0, y1 - y0))
}

/// The reply of a screenshot told the part of the desktop it shows.
fn with_area(msg: Message, area: Option<nova_ipc::Frame>) -> Message {
    match msg {
        Message::Screenshot(shot) => Message::Screenshot(Screenshot { area, ..shot }),
        other => other,
    }
}

fn failure(why: Failure) -> &'static str {
    match why {
        Failure::Constraints => "the source changed size",
        Failure::Stopped => "nothing to capture: the window or the output is gone",
        Failure::Unknown => "drawing it failed",
    }
}

/// The reply to a screenshot: its PNG written to `path`, or in the reply.
fn png_reply(size: Size<i32, Physical>, rgba: &[u8], path: Option<&Path>, max_size: Option<u32>) -> Message {
    let (width, height, rgba) = fit(size.w as u32, size.h as u32, rgba, max_size);
    let png = match encode_png(width, height, &rgba) {
        Ok(png) => png,
        Err(err) => return Message::Error { message: format!("screenshot: encoding the PNG: {err}") },
    };
    match path {
        None => Message::Screenshot(Screenshot::inline(width, height, &png)),
        Some(path) => match std::fs::write(path, &png) {
            Ok(()) => Message::Screenshot(Screenshot { width, height, path: Some(path.display().to_string()), png: None, area: None }),
            Err(err) => Message::Error { message: format!("screenshot: writing {}: {err}", path.display()) },
        },
    }
}

/// The screenshot kept in `dir` as `base` (never over another file), and
/// in the reply too, scaled to `max_size`, with the file's path.
pub fn saved_reply(size: Size<i32, Physical>, rgba: &[u8], dir: &Path, base: &str, max_size: Option<u32>) -> Message {
    let full = match encode_png(size.w as u32, size.h as u32, rgba) {
        Ok(png) => png,
        Err(err) => return Message::Error { message: format!("screenshot: encoding the PNG: {err}") },
    };
    let path = match crate::screen::shot::files::write_new(dir, base, &full) {
        Ok(path) => path,
        Err(err) => return Message::Error { message: format!("screenshot: {}: {err}", dir.display()) },
    };
    match png_reply(size, rgba, None, max_size) {
        Message::Screenshot(shot) => Message::Screenshot(Screenshot { path: Some(path.display().to_string()), ..shot }),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screenshot_tells_the_part_of_the_desktop_it_shows() {
        let screen = nova_core::Rect::new(1920.0, 0.0, 1920.0, 1080.0);
        assert_eq!(clip(nova_core::Rect::new(1800.0, -10.0, 300.0, 200.0), screen), Some(nova_core::Rect::new(1920.0, 0.0, 180.0, 190.0)));
        assert_eq!(clip(nova_core::Rect::new(0.0, 0.0, 100.0, 100.0), screen), None, "off its monitor");
        let area = Some(nova_ipc::Frame { x: 1.0, y: 2.0, w: 3.0, h: 4.0 });
        let Message::Screenshot(shot) = with_area(png_reply(Size::from((2, 2)), &[0; 16], None, None), area) else { panic!("no screenshot") };
        assert_eq!(shot.area, area);
        assert!(matches!(with_area(Message::Error { message: "x".into() }, area), Message::Error { .. }), "an error stays one");
    }

    #[test]
    fn screenshots_come_back_as_png_in_the_reply_or_in_a_file() {
        let rgba = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 1, 2, 3, 255];
        let size = Size::from((2, 2));
        let Message::Screenshot(shot) = png_reply(size, &rgba, None, None) else { panic!("no screenshot") };
        assert_eq!((shot.width, shot.height, shot.path.as_deref()), (2, 2, None));
        let png = shot.png_bytes().unwrap().unwrap();
        let mut reader = png::Decoder::new(&png[..]).read_info().unwrap();
        let mut back = vec![0; reader.output_buffer_size()];
        reader.next_frame(&mut back).unwrap();
        assert_eq!(back, rgba, "pixels survive the trip");

        let path = std::env::temp_dir().join(format!("nova-shot-test-{}.png", std::process::id()));
        let Message::Screenshot(shot) = png_reply(size, &rgba, Some(&path), None) else { panic!("no screenshot") };
        assert_eq!((shot.path.as_deref(), shot.png.as_deref()), (Some(path.to_str().unwrap()), None));
        assert_eq!(std::fs::read(&path).unwrap(), png);
        std::fs::remove_file(&path).unwrap();
        let Message::Error { message } = png_reply(size, &rgba, Some(Path::new("/nonexistent/dir/a.png")), None) else { panic!("written?") };
        assert!(message.contains("/nonexistent/dir/a.png"), "{message}");
        // Kept as the user's: a file in the folder, and the picture in the reply.
        let dir = std::env::temp_dir().join(format!("nova-shot-saved-{}", std::process::id()));
        let Message::Screenshot(shot) = saved_reply(size, &rgba, &dir, "Снимок", None) else { panic!("not saved") };
        assert_eq!(shot.path.as_deref(), Some(dir.join("Снимок.png").to_str().unwrap()));
        assert!(shot.png.is_some(), "the agent sees it too");
        assert_eq!(std::fs::read(dir.join("Снимок.png")).unwrap(), png);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
