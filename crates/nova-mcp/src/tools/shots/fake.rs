// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A NovaOS for the screenshotter's tests: a control socket that answers
//! each request with what the test says and keeps every request it got,
//! with the tools pointed at it for as long as the test holds it. Nothing
//! of the user's NovaOS is asked or seen.

use crate::host::{one_test_on_the_switch, set_target, target, Target};
use nova_ipc::{Message, Request};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixListener,
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// The fake NovaOS of one test: the tools act on it until it is dropped.
pub(crate) struct Fake {
    pub(crate) dir: PathBuf,
    seen: Arc<Mutex<Vec<Request>>>,
    before: Target,
    _alone: std::sync::MutexGuard<'static, ()>,
}

impl Fake {
    /// A NovaOS in a folder of its own whose answer to a request is `answer`'s.
    pub(crate) fn start(tag: &str, answer: impl Fn(&Request) -> Message + Send + 'static) -> Fake {
        let alone = one_test_on_the_switch();
        let dir = std::env::temp_dir().join(format!("nova-mcp-fake-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("comp.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = seen.clone();
        // Ends with the test's process: the listener is never closed.
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut lines = BufReader::new(stream.try_clone().unwrap());
                let mut out = stream;
                let mut line = String::new();
                while lines.read_line(&mut line).is_ok_and(|n| n > 0) {
                    let req: Request = serde_json::from_str(&line).unwrap();
                    let reply = answer(&req);
                    kept.lock().unwrap().push(req);
                    if out.write_all(&nova_ipc::to_line(&reply)).is_err() {
                        break;
                    }
                    line.clear();
                }
            }
        });
        let before = target();
        set_target(Target::Agent(socket));
        Fake { dir, seen, before, _alone: alone }
    }

    /// The requests it got, in order.
    pub(crate) fn seen(&self) -> Vec<Request> {
        self.seen.lock().unwrap().clone()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        set_target(self.before.clone());
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A synthetic screen: a checkerboard, so pixelation shows (no two
/// neighbours of it are alike) and nothing real is ever taken.
pub(crate) const SCREEN: (u32, u32) = (800, 400);

fn checker(w: u32, h: u32) -> Vec<u8> {
    (0..w * h).flat_map(|i| if (i % w + i / w).is_multiple_of(2) { [255, 255, 255, 255] } else { [0, 0, 0, 255] }).collect()
}

/// A fake NovaOS that shows the synthetic screen and keeps screenshots in
/// `folder`, told as a full path beside a `~` path that this process would
/// read differently (`None`: it does not say). A request to save the
/// picture itself is refused: here nothing may reach the disk unprocessed.
pub(crate) fn screen(tag: &str, folder: Option<PathBuf>) -> Fake {
    screen_at(tag, folder, Some(AREA))
}

/// The part of the desktop the synthetic screen shows, logical pixels: at
/// scale 2, off the origin, so a blur placed by it shows where it went.
pub(crate) const AREA: nova_ipc::Frame = nova_ipc::Frame { x: 100.0, y: 50.0, w: 400.0, h: 200.0 };

/// [`screen`] telling `area` with the picture (`None`: an older NovaOS).
pub(crate) fn screen_at(tag: &str, folder: Option<PathBuf>, area: Option<nova_ipc::Frame>) -> Fake {
    use nova_ipc::Screenshot;
    Fake::start(tag, move |req| match req {
        Request::SettingsModel { section, .. } if section == "screenshots" => match &folder {
            Some(f) => {
                let model = nova_settings::ShotsModel { path: "~/Снимки".into(), dir: f.display().to_string(), ..Default::default() };
                Message::SettingsModel { model: Box::new(model.into()) }
            }
            None => Message::Error { message: "no settings here".into() },
        },
        Request::Screenshot { save: true, .. } | Request::Screenshot { path: Some(_), .. } => Message::Error { message: "NovaOS must not save it".into() },
        Request::Screenshot { max_size, .. } => {
            let screen = checker(SCREEN.0, SCREEN.1);
            let (w, h, rgba) = nova_screenshot::pixels::fit(SCREEN.0, SCREEN.1, &screen, *max_size);
            Message::Screenshot(Screenshot { area, ..Screenshot::inline(w, h, &nova_image::encode_png(w, h, &rgba).unwrap()) })
        }
        _ => Message::Error { message: "not in this test".into() },
    })
}

/// The files in `dir`, none when it is not there.
pub(crate) fn files_in(dir: &std::path::Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default()
}
