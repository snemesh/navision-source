// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Opening a preview beside the Помощник window: the browser is started
//! with the page (a profile of its own, DevTools on: [`super::pick`]), its new window is told apart by the compositor's
//! `WindowOpened` (a Chrome window, as `nova-mcp`'s test browser tells its
//! own), and set beside this window with `SetFrame` — on the side with
//! room, or, with room on neither, the two halves of the monitor.
//!
//! Nothing waits on a clock: the thread reads the compositor's events,
//! which come only when something happens, and stops at the browser's
//! window, at a browser that failed to start, or at a newer preview.
//! Outside NovaOS (no control socket) the page just opens.

use nova_ipc::{Client, Event, Frame, Request, WindowInfo};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

/// The narrowest a page beside the window is made: a phone's page laid out
/// at 2×, the narrowest most sites still lay out for a desktop. Less room
/// on both sides: the monitor is halved instead.
pub const MIN_WIDTH: f32 = 640.0;
/// Between the two windows, as tiling leaves.
const GAP: f32 = 8.0;

/// Previews opened; a thread whose number is no longer the last gives up.
static LAST: AtomicU64 = AtomicU64::new(0);

/// Where the browser goes beside `own` in `area` (the monitor's work area),
/// and where `own` goes if it must make room.
pub fn beside(own: Frame, area: Frame) -> (Frame, Option<Frame>) {
    let right = area.x + area.w - (own.x + own.w) - GAP;
    let left = own.x - area.x - GAP;
    if right >= MIN_WIDTH {
        return (Frame { x: own.x + own.w + GAP, y: own.y, w: right, h: own.h }, None);
    }
    if left >= MIN_WIDTH {
        return (Frame { x: area.x, y: own.y, w: left, h: own.h }, None);
    }
    let (mine, other) = halves(area);
    (other, Some(mine))
}

/// The two halves of `area` (the monitor's work area), tiling's gap between.
pub fn halves(area: Frame) -> (Frame, Frame) {
    let half = ((area.w - GAP) / 2.0).floor();
    (Frame { x: area.x, y: area.y, w: half, h: area.h }, Frame { x: area.x + half + GAP, y: area.y, w: area.w - half - GAP, h: area.h })
}

/// Start a second window of this program (`start` → its process) and set
/// the two side by side, halves of this window's monitor: this one on the
/// left; when the second closes, this one goes back where it was. Blocks
/// while the second window is open (on the compositor's events, which
/// come only when something happens): run it on a thread. Outside NovaOS
/// the window just opens.
pub fn split(start: impl FnOnce() -> Result<u32, String>) -> Result<(), String> {
    let (Ok(mut ctl), Ok(mut events)) = (Client::connect(), Client::connect()) else { return start().map(drop) };
    let windows = ctl.windows().map_err(|e| e.to_string())?;
    let own = windows.iter().find(|w| w.pid == Some(std::process::id())).cloned();
    let area = ctl.outputs().ok().and_then(|o| o.into_iter().find(|o| own.as_ref().is_some_and(|w| w.output == o.name)).map(|o| o.work_area));
    events.act(&Request::Subscribe).map_err(|e| e.to_string())?;
    let child = start()?;
    let Some((own, area)) = own.zip(area) else { return Ok(()) };
    let mut second = None;
    loop {
        match events.next_event() {
            Ok(Some(Event::WindowOpened { window })) if window.pid == Some(child) && second.is_none() => {
                let (left, right) = halves(area);
                ctl.act(&Request::SetFrame { id: own.id, frame: left }).map_err(|e| e.to_string())?;
                ctl.act(&Request::SetFrame { id: window.id, frame: right }).map_err(|e| e.to_string())?;
                second = Some(window.id);
            }
            // The second went: this one gets its room back, unless it went too.
            Ok(Some(Event::WindowClosed { id })) if Some(id) == second => {
                let _ = ctl.act(&Request::SetFrame { id: own.id, frame: own.frame });
                return Ok(());
            }
            Ok(Some(Event::WindowClosed { id })) if id == own.id => return Ok(()),
            Ok(Some(_)) => {}
            // The compositor went away: nothing to place.
            Ok(None) | Err(_) => return Ok(()),
        }
    }
}

/// A browser's window: Chrome's or Chromium's app id.
pub fn browser_window(w: &WindowInfo) -> bool {
    let app = w.app_id.to_ascii_lowercase();
    app.contains("chrome") || app.contains("chromium")
}

/// `$NOVA_BROWSER` (a check's own browser), else `scripts/nova-browser` of
/// this build or installation (the window runs from its `target/release`),
/// else from `PATH`.
fn browser() -> PathBuf {
    if let Some(p) = std::env::var_os("NOVA_BROWSER").filter(|p| !p.is_empty()) {
        return p.into();
    }
    let script = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.parent()?.parent()?.join("scripts/nova-browser")));
    script.filter(|p| p.is_file()).unwrap_or_else(|| "nova-browser".into())
}

/// Open `url` beside this window. Blocks until the window is placed (or
/// cannot be): run it on a thread. A server address that refuses is an
/// error, said in words.
pub fn open(url: &str) -> Result<(), String> {
    if let Some(addr) = server_of(url) {
        // This machine answers at once: refused, or accepted by the kernel.
        if std::net::TcpStream::connect(addr.as_str()).is_err() {
            return Err(crate::words::chat::server_silent(&addr));
        }
    }
    let me = LAST.fetch_add(1, Ordering::SeqCst) + 1;
    // Outside NovaOS: just the page.
    let (Ok(mut ctl), Ok(mut events)) = (Client::connect(), Client::connect()) else { return start(url).map(drop) };
    let windows = ctl.windows().map_err(|e| e.to_string())?;
    let pid = std::process::id();
    let own = windows.iter().find(|w| w.pid == Some(pid)).cloned();
    let area = ctl.outputs().ok().and_then(|o| o.into_iter().find(|o| own.as_ref().is_some_and(|w| w.output == o.name)).map(|o| o.work_area));
    events.act(&Request::Subscribe).map_err(|e| e.to_string())?;
    let failed = start(url)?;
    let Some((own, area)) = own.zip(area) else { return Ok(()) };
    loop {
        if LAST.load(Ordering::SeqCst) != me || failed.load(Ordering::SeqCst) {
            return Ok(());
        }
        match events.next_event() {
            Ok(Some(Event::WindowOpened { window })) if browser_window(&window) && window.pid != Some(pid) => {
                let (page, mine) = beside(own.frame, area);
                if let Some(mine) = mine {
                    let _ = ctl.act(&Request::SetFrame { id: own.id, frame: mine });
                }
                return ctl.act(&Request::SetFrame { id: window.id, frame: page }).map_err(|e| e.to_string());
            }
            Ok(Some(_)) => {}
            // The compositor went away: nothing to place.
            Ok(None) | Err(_) => return Ok(()),
        }
    }
}

/// Start the browser on `url` in a process group of its own (it outlives
/// this window); the flag rises if it fails, and the failure is logged.
fn start(url: &str) -> Result<Arc<AtomicBool>, String> {
    let program = browser();
    let profile = super::pick::profile();
    // NovaOS's frame for a new profile; a running browser keeps its own.
    if let Err(err) = nova_devtools::own_frame(&profile) {
        tracing::warn!(%err, "preview: the browser's profile");
    }
    let mut c = Command::new(&program);
    // The address first: a switch after it is read all the same. A new
    // profile asks no first-run questions: the page is what was asked for.
    c.arg(url).arg(format!("--user-data-dir={}", profile.display())).args(["--remote-debugging-port=0", "--no-first-run", "--no-default-browser-check"]);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).process_group(0);
    let child = c.spawn().map_err(|e| crate::words::chat::browser_fails(&program.display(), &e))?;
    let failed = Arc::new(AtomicBool::new(false));
    let flag = failed.clone();
    // nova-browser hands the page to a running Chrome and ends, or stays as
    // the browser: either way it is reaped here when it ends.
    let reaped = std::thread::Builder::new().name("nova-brain-browser".into()).spawn(move || match child.wait_with_output() {
        Ok(out) if !out.status.success() => {
            flag.store(true, Ordering::SeqCst);
            tracing::warn!(status = %out.status, said = %String::from_utf8_lossy(&out.stderr).trim(), "preview: the browser failed");
        }
        Ok(_) => {}
        Err(err) => tracing::warn!(%err, "preview: cannot reap the browser"),
    });
    if let Err(err) = reaped {
        tracing::warn!(%err, "preview: the browser is not reaped");
    }
    Ok(failed)
}


/// `host:port` of a local `http(s)://` address.
fn server_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let port = match scheme {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    let host_port = rest.split(['/', '?', '#']).next()?;
    let (host, port) = match host_port.rsplit_once(':').filter(|(h, _)| !h.ends_with(']') || host_port.starts_with('[')) {
        Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) && !p.is_empty() => (h, p.parse().ok()?),
        _ => (host_port, port),
    };
    Some(format!("{host}:{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(x: f32, y: f32, w: f32, h: f32) -> Frame {
        Frame { x, y, w, h }
    }

    #[test]
    fn the_page_goes_where_there_is_room_else_the_monitor_is_halved() {
        let area = f(0.0, 32.0, 2560.0, 1360.0);
        assert_eq!(beside(f(40.0, 60.0, 1200.0, 900.0), area), (f(1248.0, 60.0, 1312.0, 900.0), None), "to its right");
        assert_eq!(beside(f(1500.0, 60.0, 1000.0, 900.0), area), (f(0.0, 60.0, 1492.0, 900.0), None), "to its left");
        let (page, mine) = beside(f(100.0, 40.0, 2300.0, 1300.0), area);
        assert_eq!((page, mine), (f(1284.0, 32.0, 1276.0, 1360.0), Some(f(0.0, 32.0, 1276.0, 1360.0))), "halves");
        let second = f(2560.0, 0.0, 1920.0, 1080.0);
        assert_eq!(beside(f(2600.0, 40.0, 1000.0, 800.0), second).0.x, 3608.0, "a monitor to the right of another");
        assert_eq!(halves(area), (f(0.0, 32.0, 1276.0, 1360.0), f(1284.0, 32.0, 1276.0, 1360.0)), "two chats side by side");
    }

    #[test]
    fn servers_and_their_ports() {
        assert_eq!(server_of("http://localhost:5173/x").as_deref(), Some("localhost:5173"));
        assert_eq!(server_of("http://127.0.0.1/").as_deref(), Some("127.0.0.1:80"));
        assert_eq!(server_of("https://localhost").as_deref(), Some("localhost:443"));
        assert_eq!(server_of("http://[::1]:8080").as_deref(), Some("[::1]:8080"));
        assert_eq!(server_of("file:///p/index.html"), None);
    }

    #[test]
    fn a_stopped_server_says_so() {
        // A port nobody listens on and nobody else can take while the test
        // runs: the local end of a connected client socket. A port bound and
        // let go could be taken by a parallel test, which then answered.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let port = client.local_addr().unwrap().port();
        let err = open(&format!("http://127.0.0.1:{port}/")).unwrap_err();
        drop((client, listener));
        assert!(err.contains("не отвечает"), "{err}");
    }
}
