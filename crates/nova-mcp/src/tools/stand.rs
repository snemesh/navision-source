// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Стенд»: a build of NovaOS under test in a window of the user's, to see
//! a change work before it lands. `desk_open` with `build` (a worktree's
//! `target/release`) starts that build's `nova-comp --stand NAME`, nested as
//! «Стол агента» is but under the build's name, so sessions checking
//! different builds each have their own. A stand of the same name that runs
//! is closed first: what is checked is always the build on disk now. The
//! user's compositor starts it like a dock app (`Request::Spawn`) and shows
//! its window; the command line is planned without touching anything
//! ([`plan`]).

use crate::host::{connect_user, nova};
use crate::process::{self, Ended};
use crate::tools::web::watch::exited;
use nova_ipc::{Frame, NotReady, Request, WindowInfo};
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// How long a stand that was just started may take to show up as a
/// process: the user's compositor starts it at once, so one not seen by
/// then never ran.
const SEEN_WAIT: Duration = Duration::from_secs(15);
/// How long a stand asked to close may take to exit: it closes its apps
/// and goes in a second, far slower on a busy machine. Past it, it is
/// ended (SIGTERM, then SIGKILL).
const CLOSE_WAIT: Duration = Duration::from_secs(30);
/// How long a stand that got SIGTERM may take to exit before SIGKILL.
const TERM_WAIT: Duration = Duration::from_secs(10);
/// How often a closing stand's socket is tried when its process is unknown.
const KNOCK: Duration = Duration::from_millis(100);
/// Share of the user's work area a stand's window takes by default, and
/// the smallest it takes (a desktop with a dock and a window).
const SHARE: f32 = 0.7;
const MIN_SIZE: (u32, u32) = (800, 560);

/// The frame that gives a window of `frame` with content `content` (NovaOS's
/// title bar around it) content of `size`, centred in work area `area` and
/// kept inside it.
pub fn frame_for(size: (u32, u32), frame: Frame, content: Option<Frame>, area: Frame) -> Frame {
    let (dw, dh) = content.map_or((0.0, 0.0), |c| ((frame.w - c.w).max(0.0), (frame.h - c.h).max(0.0)));
    let w = (size.0 as f32 + dw).min(area.w);
    let h = (size.1 as f32 + dh).min(area.h);
    Frame { x: area.x + (area.w - w) / 2.0, y: area.y + (area.h - h) / 2.0, w, h }
}

/// How a stand of a build starts and where it answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub name: String,
    /// The command line, for the user's compositor (split at spaces).
    pub argv: Vec<String>,
    /// Its agents' control socket.
    pub socket: PathBuf,
    /// Its window's app id among the user's windows.
    pub app_id: String,
}

/// The checkout a build folder belongs to: the nearest folder above it with
/// the design tokens and the session scripts.
pub fn checkout(build: &Path) -> Option<PathBuf> {
    build.ancestors().skip(1).find(|d| d.join("design/tokens.json").is_file() && d.join("scripts/nova-term").is_file()).map(Path::to_path_buf)
}

/// The window size: as asked (either side 0: from the work area), else
/// [`SHARE`] of the user's work area `area`, never under [`MIN_SIZE`].
pub fn size(asked: Option<(u32, u32)>, area: (f32, f32)) -> (u32, u32) {
    let share = |v: f32, min: u32| ((v * SHARE).round() as u32).max(min);
    let (w, h) = asked.unwrap_or((0, 0));
    let w = if w > 0 { w } else { share(area.0, MIN_SIZE.0) };
    let h = if h > 0 { h } else { share(area.1, MIN_SIZE.1) };
    (w.max(MIN_SIZE.0), h.max(MIN_SIZE.1))
}

/// The stand of `build` (a folder with `nova-comp`) at `size`, nested in
/// the desktop on `outer`; its apps and look come from the build's
/// checkout when there is one.
pub fn plan(build: &Path, size: (u32, u32), outer: Option<&OsStr>) -> Result<Plan, String> {
    if !build.is_absolute() {
        return Err(format!("build must be an absolute folder (a worktree's target/release), not {}", build.display()));
    }
    let comp = build.join("nova-comp");
    if !comp.is_file() {
        return Err(format!("{} has no nova-comp: build it first (cargo build --release --workspace --bins)", build.display()));
    }
    let root = checkout(build);
    let from = root.as_deref().unwrap_or(build);
    let name = from.file_name().and_then(OsStr::to_str).and_then(nova_ipc::stand_name).ok_or_else(|| format!("cannot name a stand after {}", from.display()))?;
    let path = |p: &Path| p.to_string_lossy().into_owned();
    let mut argv = vec![path(&comp), "--stand".into(), name.clone(), "--size".into(), format!("{}x{}", size.0, size.1)];
    if let Some(root) = &root {
        argv.extend(["--tokens".into(), path(&root.join("design/tokens.json"))]);
        for (flag, script) in [("--terminal", "nova-term"), ("--claude", "nova-claude"), ("--browser", "nova-browser")] {
            argv.extend([flag.into(), path(&root.join("scripts").join(script))]);
        }
    }
    // The compositor splits the command line at spaces.
    if let Some(bad) = argv.iter().find(|a| a.chars().any(char::is_whitespace)) {
        return Err(format!("cannot start a stand: «{bad}» has a space in it"));
    }
    Ok(Plan { socket: nova_ipc::stand_socket(outer, &name), app_id: nova_ipc::stand_app_id(&name), name, argv })
}

/// The real outer display, including when the caller sees the cage's alias
/// `<agent-folder>/wayland`. Guessing from WAYLAND_DISPLAY names the wrong stand.
pub(super) fn outer_wayland() -> Result<String, String> {
    let req = Request::AgentDesk { action: nova_ipc::DeskAction::Status, width: None, height: None };
    match connect_user()?.request(&req).map_err(nova)? {
        nova_ipc::Message::AgentDesk(info) => info.wayland.strip_suffix("-agent").map(str::to_owned)
            .ok_or_else(|| format!("invalid agent desktop display: {}", info.wayland)),
        other => Err(format!("unexpected desktop status: {other:?}")),
    }
}

/// Start the stand of `build`, a fresh one: one of the same name that runs
/// is closed first. Its window among the user's, once shown.
pub fn open(build: &Path, asked: Option<(u32, u32)>) -> Result<(Plan, Option<u64>), String> {
    let mut user = connect_user()?;
    let outputs = user.outputs().map_err(nova)?;
    let work = outputs.iter().find(|o| o.active).or(outputs.first()).map_or(Frame { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 }, |o| o.work_area);
    let size = size(asked, (work.w, work.h));
    let outer = outer_wayland()?;
    let plan = plan(build, size, Some(OsStr::new(&outer)))?;
    close(&plan.name, &plan.socket)?;
    user.act(&Request::Spawn { command: plan.argv.join(" ") }).map_err(nova)?;
    // As long as it runs: a stand starts slowly on a busy machine.
    match nova_ipc::wait_starting(&plan.socket, nova_ipc::START_PATIENCE, alive(&plan.name)) {
        Ok(_) => {}
        Err(e @ NotReady::Gone(_)) => {
            return Err(format!(
                "the stand «{}» did not start: {e}. A build from before stands does not know --stand: merge main into the worktree and build again.",
                plan.name
            ))
        }
        Err(e) => {
            let ended = end_all(&plan.name);
            return Err(format!("the stand «{}» {e}: it is hung, and was ended{ended}. Try desk_open again; if it hangs again, its build does.", plan.name));
        }
    }
    // The user's compositor opens it at the size of any new window: the
    // size asked for, centred, as for «Стол агента».
    let window = windows_of(&plan.app_id)?.into_iter().max_by_key(|w| w.id);
    if let Some(w) = &window {
        let frame = frame_for(size, w.frame, w.content, work);
        user.act(&Request::SetFrame { id: w.id, frame }).map_err(nova)?;
    }
    Ok((plan, window.map(|w| w.id)))
}

/// Whether stand `name` still runs, asked while it starts: its process,
/// once seen, must stay; one never seen within [`SEEN_WAIT`] never ran.
fn alive(name: &str) -> impl FnMut() -> Result<(), String> + '_ {
    let (begun, mut seen) = (Instant::now(), false);
    move || {
        if !process::with_args(&["--stand", name]).is_empty() {
            seen = true;
            Ok(())
        } else if seen {
            Err("its nova-comp exited while starting (the session log says why)".into())
        } else if begun.elapsed() >= SEEN_WAIT {
            Err(format!("its nova-comp was not running {} s after the user's NovaOS was asked to start it", SEEN_WAIT.as_secs()))
        } else {
            Ok(())
        }
    }
}

/// End every process of stand `name` → what was done, for a message.
fn end_all(name: &str) -> String {
    let how: Vec<String> = process::with_args(&["--stand", name]).into_iter().map(|pid| format!("{pid}: {:?}", process::end(pid, TERM_WAIT))).collect();
    if how.is_empty() {
        String::new()
    } else {
        format!(" ({})", how.join(", "))
    }
}

/// How [`close`] went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// No stand of that name was open.
    NotOpen,
    /// It closed as its close button closes it.
    Closed,
    /// It did not exit within [`CLOSE_WAIT`] and was ended with signals.
    Ended,
}

/// Close stand `name` (agents' socket `socket`), as its close button does,
/// and wait for it to go; one that does not go in [`CLOSE_WAIT`] is ended.
pub fn close(name: &str, socket: &Path) -> Result<Closed, String> {
    let ids: Vec<u64> = windows_of(&nova_ipc::stand_app_id(name))?.into_iter().map(|w| w.id).collect();
    let pids = process::with_args(&["--stand", name]);
    if ids.is_empty() && pids.is_empty() {
        return Ok(Closed::NotOpen);
    }
    let mut user = connect_user()?;
    for id in &ids {
        user.act(&Request::Close { id: *id }).map_err(nova)?;
    }
    if pids.is_empty() {
        // Its process is not to be seen: wait for its socket to go quiet.
        let until = Instant::now() + CLOSE_WAIT;
        while answers(socket) {
            if Instant::now() >= until {
                return Err(format!("the stand «{name}» did not close within {} s, and its process is not to be found to end it", CLOSE_WAIT.as_secs()));
            }
            std::thread::sleep(KNOCK);
        }
        return Ok(Closed::Closed);
    }
    let mut closed = Closed::Closed;
    for pid in pids {
        if exited(pid, CLOSE_WAIT) {
            continue;
        }
        closed = Closed::Ended;
        if process::end(pid, TERM_WAIT) == Ended::Stuck {
            return Err(format!("the stand «{name}» (process {pid}) did not exit in {} s, nor after SIGTERM and SIGKILL", CLOSE_WAIT.as_secs()));
        }
    }
    Ok(closed)
}

/// Whether a stand answers on `socket`.
pub fn answers(socket: &Path) -> bool {
    nova_ipc::Client::connect_to(socket).and_then(|mut c| c.version()).is_ok()
}

/// The user's windows with app id `app_id`.
fn windows_of(app_id: &str) -> Result<Vec<WindowInfo>, String> {
    Ok(connect_user()?.windows().map_err(nova)?.into_iter().filter(|w| w.app_id == app_id).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A worktree with a build and a checkout's tokens and scripts.
    fn tree(name: &str, with_checkout: bool) -> PathBuf {
        let root = std::env::temp_dir().join(format!("nova-mcp-stand-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&root);
        let build = root.join("target/release");
        std::fs::create_dir_all(&build).unwrap();
        std::fs::write(build.join("nova-comp"), "").unwrap();
        if with_checkout {
            std::fs::create_dir_all(root.join("design")).unwrap();
            std::fs::create_dir_all(root.join("scripts")).unwrap();
            std::fs::write(root.join("design/tokens.json"), "{}").unwrap();
            std::fs::write(root.join("scripts/nova-term"), "").unwrap();
        }
        root
    }

    #[test]
    fn a_stand_is_named_after_its_worktree_and_runs_its_scripts() {
        let root = tree("Fix_Dock", true);
        let build = root.join("target/release");
        let p = plan(&build, (1600, 900), Some(OsStr::new("wayland-nova"))).unwrap();
        let name = format!("nova-mcp-stand-{}-fix-dock", std::process::id());
        assert_eq!(p.name, name);
        assert_eq!(p.app_id, format!("nova-stand-{name}"));
        assert_eq!(p.socket, nova_ipc::stand_socket(Some(OsStr::new("wayland-nova")), &name));
        let s = |p: PathBuf| p.to_string_lossy().into_owned();
        assert_eq!(p.argv[..5], [s(build.join("nova-comp")), "--stand".into(), name.clone(), "--size".into(), "1600x900".into()]);
        assert!(p.argv.windows(2).any(|w| w == [String::from("--tokens"), s(root.join("design/tokens.json"))]));
        assert!(p.argv.windows(2).any(|w| w == [String::from("--browser"), s(root.join("scripts/nova-browser"))]), "the dock's apps of the build's checkout");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn without_a_checkout_the_build_folder_names_it() {
        let root = tree("bare", false);
        let p = plan(&root.join("target/release"), (800, 560), None).unwrap();
        assert_eq!(p.name, "release");
        assert_eq!(p.argv.len(), 5, "no tokens or scripts to point at: {:?}", p.argv);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_build_must_be_there() {
        assert!(plan(Path::new("target/release"), (800, 560), None).unwrap_err().contains("absolute"));
        let err = plan(Path::new("/nonexistent/target/release"), (800, 560), None).unwrap_err();
        assert!(err.contains("no nova-comp") && err.contains("cargo build"), "{err}");
    }

    #[test]
    fn the_window_is_set_to_the_size_with_its_title_bar_and_centred() {
        let f = |x, y, w, h| Frame { x, y, w, h };
        let area = f(0.0, 50.0, 1920.0, 960.0);
        // A 44 px title bar above content of 1138×563.
        let placed = frame_for((1200, 800), f(391.0, 213.0, 1138.0, 607.0), Some(f(391.0, 257.0, 1138.0, 563.0)), area);
        assert_eq!(placed, f(360.0, 108.0, 1200.0, 844.0));
        assert_eq!(frame_for((4000, 3000), f(0.0, 0.0, 10.0, 10.0), None, area), area, "never larger than the work area");
    }

    #[test]
    fn the_window_takes_most_of_the_work_area_unless_asked() {
        assert_eq!(size(None, (2536.0, 1340.0)), (1775, 938));
        assert_eq!(size(Some((1600, 1000)), (2536.0, 1340.0)), (1600, 1000));
        assert_eq!(size(Some((1600, 0)), (2536.0, 1340.0)), (1600, 938), "the missing side from the work area");
        assert_eq!(size(Some((10, 10)), (1000.0, 600.0)), MIN_SIZE);
    }
}
