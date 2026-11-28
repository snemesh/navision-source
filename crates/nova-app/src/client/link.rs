// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The app's link to the desktop as a state machine with no Wayland in it:
//! up, lost and waiting for the compositor to come back on the same
//! socket, then up again or over. Also where that socket and the session's
//! mark are, and what the runtime folder's watch saw. [`super::reconnect`]
//! runs it on the loop.
//!
//! The wait has no time limit: it costs nothing (the process sleeps on the
//! folder's watch), and a limit would end an app holding unsaved work
//! while a loaded machine or a crash loop falling back to the spare build
//! takes its time. What ends it is the session: `nova-hold` (the session's
//! holder) keeps the mark `<socket>.alive` next to the socket while it keeps a
//! compositor on it, through restarts and crashes, and removes it when it
//! stops for good. Without a mark when the desktop goes (a compositor no
//! supervisor started: a headless check, a nested one) nobody brings that
//! desktop back, and the app exits at once, as it did before reconnects.

use std::{
    ffi::{OsStr, OsString},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    time::Duration,
};

/// Between tries to connect once the socket is there. A compositor binds
/// its socket and listens on it in two system calls microseconds apart; a
/// connect between them is refused, and no second file event follows.
pub(super) const RETRY_GAP: Duration = Duration::from_millis(100);

/// Tries after the socket appears: a second of [`RETRY_GAP`]s.
const RETRIES: u32 = 10;

/// Why the link went down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Loss {
    /// The compositor went away: the socket closed (a crash, a restart).
    Gone,
    /// The compositor ended the connection over a protocol error: a
    /// reconnect would most likely meet the same error.
    Protocol(String),
}

/// What the app does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Step {
    /// Wait for the socket to appear, or the session's mark to go.
    Wait,
    /// Try to connect now.
    Connect,
    /// Try to connect again after this long.
    Retry(Duration),
    /// The window is back.
    Up,
    /// No desktop any more: finish the work in progress and exit.
    Exit(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Up,
    /// Lost; `tries` left before waiting for the next file event.
    Waiting { tries: u32 },
    Over,
}

/// The link and whether it may come back at all.
#[derive(Debug)]
pub(super) struct Link {
    state: State,
    /// The socket to come back on; None: the connection came as a file
    /// descriptor (`WAYLAND_SOCKET`), which no new compositor can hand over.
    socket: Option<PathBuf>,
}

impl Link {
    pub(super) fn new(socket: Option<PathBuf>) -> Self {
        Self { state: State::Up, socket }
    }

    pub(super) fn socket(&self) -> Option<&Path> {
        self.socket.as_deref()
    }

    /// The session's mark: `<socket>.alive`, next to the socket.
    pub(super) fn mark(&self) -> Option<PathBuf> {
        self.socket.as_deref().map(mark_of)
    }

    /// The connection broke. `stay`: the window may come back (the app did
    /// not opt out, is not another app's dialog, and is not closing).
    /// `supervised`: the session's mark is there.
    pub(super) fn lost(&mut self, loss: Loss, stay: bool, supervised: bool) -> Step {
        if self.state != State::Up {
            return Step::Wait;
        }
        let exit = match (&loss, stay, &self.socket, supervised) {
            (Loss::Protocol(err), ..) => Some(format!("the desktop ended the connection over a protocol error: {err}")),
            (_, false, ..) => Some("the window does not come back after the desktop".into()),
            (_, _, None, _) => Some("the desktop handed over its connection, not a socket to come back to".into()),
            (.., false) => Some("no session supervisor brings this desktop back (no mark next to its socket)".into()),
            _ => None,
        };
        if let Some(why) = exit {
            self.state = State::Over;
            return Step::Exit(why);
        }
        // The compositor may already be back: one try at once.
        self.state = State::Waiting { tries: 0 };
        Step::Connect
    }

    /// Something appeared in the runtime folder by the socket's name.
    pub(super) fn socket_seen(&mut self) -> Step {
        match self.state {
            State::Waiting { .. } => {
                self.state = State::Waiting { tries: RETRIES };
                Step::Connect
            }
            _ => Step::Wait,
        }
    }

    /// A try to connect failed.
    pub(super) fn failed(&mut self) -> Step {
        match self.state {
            State::Waiting { tries } if tries > 0 => {
                self.state = State::Waiting { tries: tries - 1 };
                Step::Retry(RETRY_GAP)
            }
            _ => Step::Wait,
        }
    }

    /// The window is up on a new connection.
    pub(super) fn connected(&mut self) -> Step {
        match self.state {
            State::Waiting { .. } => {
                self.state = State::Up;
                Step::Up
            }
            _ => Step::Wait,
        }
    }

    /// The session's mark went: the supervisor stopped for good.
    pub(super) fn session_over(&mut self) -> Step {
        match self.state {
            State::Waiting { .. } => {
                self.state = State::Over;
                Step::Exit("the session ended (its supervisor stopped)".into())
            }
            _ => Step::Wait,
        }
    }
}

/// The session's mark of the socket at `socket`: `<socket>.alive`.
pub(super) fn mark_of(socket: &Path) -> PathBuf {
    let mut name = OsString::from(socket.as_os_str());
    name.push(".alive");
    name.into()
}

/// The socket `WAYLAND_DISPLAY` names: a path of its own when absolute,
/// else a name in the runtime folder (`wayland-0` when unset, as
/// libwayland reads it). None when the connection is an inherited
/// descriptor (`WAYLAND_SOCKET`) or there is no runtime folder.
pub(super) fn socket_path(display: Option<&OsStr>, runtime: Option<&OsStr>, inherited: bool) -> Option<PathBuf> {
    if inherited {
        return None;
    }
    let display = Path::new(display.filter(|d| !d.is_empty()).unwrap_or(OsStr::new("wayland-0")));
    if display.is_absolute() {
        return Some(display.to_owned());
    }
    Some(Path::new(runtime.filter(|r| !r.is_empty())?).join(display))
}

/// What the runtime folder's watch reported.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Seen {
    /// A file by the socket's name was made or moved in.
    pub(super) socket: bool,
    /// The session's mark was removed or moved away.
    pub(super) mark_gone: bool,
}

/// Read a buffer of `inotify_event`s for the socket's `name` and its mark's.
pub(super) fn scan(buf: &[u8], name: &OsStr, mark: &OsStr) -> Seen {
    const HEADER: usize = 16;
    let mut seen = Seen::default();
    let mut at = 0;
    while at + HEADER <= buf.len() {
        let word = |i: usize| u32::from_ne_bytes([buf[at + i], buf[at + i + 1], buf[at + i + 2], buf[at + i + 3]]);
        let (mask, len) = (word(4), word(12) as usize);
        let end = (at + HEADER + len).min(buf.len());
        let raw = &buf[at + HEADER..end];
        let file = &raw[..raw.iter().position(|&b| b == 0).unwrap_or(raw.len())];
        seen.socket |= mask & (libc::IN_CREATE | libc::IN_MOVED_TO) != 0 && file == name.as_bytes();
        seen.mark_gone |= mask & (libc::IN_DELETE | libc::IN_MOVED_FROM) != 0 && file == mark.as_bytes();
        at = end;
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link() -> Link {
        Link::new(Some("/run/user/1000/wayland-nova".into()))
    }

    #[test]
    fn a_lost_desktop_is_waited_for_and_the_window_comes_back() {
        let mut l = link();
        assert_eq!(l.lost(Loss::Gone, true, true), Step::Connect, "one try at once");
        assert_eq!(l.failed(), Step::Wait, "then the socket's file is waited for, however long");
        assert_eq!(l.socket_seen(), Step::Connect);
        assert_eq!(l.connected(), Step::Up);
        assert_eq!(l.lost(Loss::Gone, true, true), Step::Connect, "and again after the next restart");
    }

    #[test]
    fn a_refused_connect_after_the_socket_appears_is_tried_again_for_a_while() {
        let mut l = link();
        l.lost(Loss::Gone, true, true);
        l.socket_seen();
        for _ in 0..RETRIES {
            assert_eq!(l.failed(), Step::Retry(RETRY_GAP));
        }
        assert_eq!(l.failed(), Step::Wait, "then the next file event");
        assert_eq!(l.socket_seen(), Step::Connect);
        assert_eq!(l.failed(), Step::Retry(RETRY_GAP), "a new socket brings new tries");
    }

    #[test]
    fn the_end_of_the_session_ends_the_app() {
        let mut l = link();
        l.lost(Loss::Gone, true, true);
        assert!(matches!(l.session_over(), Step::Exit(why) if why.contains("session ended")));
        assert_eq!(l.socket_seen(), Step::Wait, "over is over");
        assert_eq!(l.connected(), Step::Wait);
    }

    #[test]
    fn some_losses_are_not_waited_out() {
        assert!(matches!(link().lost(Loss::Protocol("bad".into()), true, true), Step::Exit(why) if why.contains("bad")));
        assert!(matches!(link().lost(Loss::Gone, false, true), Step::Exit(_)), "the app opted out");
        assert!(matches!(Link::new(None).lost(Loss::Gone, true, true), Step::Exit(_)), "an inherited descriptor");
        assert!(matches!(link().lost(Loss::Gone, true, false), Step::Exit(why) if why.contains("supervisor")), "nobody brings it back");
    }

    #[test]
    fn nothing_happens_while_up() {
        let mut l = link();
        assert_eq!(l.socket_seen(), Step::Wait);
        assert_eq!(l.failed(), Step::Wait);
        assert_eq!(l.session_over(), Step::Wait, "a mark that goes later does not end a window that is back");
        assert_eq!(l.connected(), Step::Wait);
    }

    #[test]
    fn the_socket_is_found_as_libwayland_finds_it() {
        let run = Some(OsStr::new("/run/user/1000"));
        assert_eq!(socket_path(Some(OsStr::new("wayland-nova")), run, false), Some("/run/user/1000/wayland-nova".into()));
        assert_eq!(socket_path(None, run, false), Some("/run/user/1000/wayland-0".into()));
        assert_eq!(socket_path(Some(OsStr::new("/tmp/w/wayland-t")), None, false), Some("/tmp/w/wayland-t".into()));
        assert_eq!(socket_path(Some(OsStr::new("wayland-nova")), None, false), None);
        assert_eq!(socket_path(Some(OsStr::new("wayland-nova")), run, true), None, "WAYLAND_SOCKET");
        assert_eq!(link().mark(), Some("/run/user/1000/wayland-nova.alive".into()), "as nova-hold names it");
    }

    fn event(mask: u32, name: &str) -> Vec<u8> {
        let mut name = name.as_bytes().to_vec();
        name.resize(name.len().div_ceil(16) * 16, 0);
        let mut e = Vec::new();
        for word in [1u32, mask, 0, name.len() as u32] {
            e.extend_from_slice(&word.to_ne_bytes());
        }
        e.extend_from_slice(&name);
        e
    }

    #[test]
    fn the_watch_tells_the_socket_and_the_mark_from_other_files() {
        let (name, mark) = (OsStr::new("wayland-nova"), OsStr::new("wayland-nova.alive"));
        let mut buf = event(libc::IN_CREATE, "wayland-nova.lock");
        assert_eq!(scan(&buf, name, mark), Seen::default());
        buf.extend(event(libc::IN_CREATE, "wayland-nova"));
        assert_eq!(scan(&buf, name, mark), Seen { socket: true, mark_gone: false });
        assert_eq!(scan(&event(libc::IN_DELETE, "wayland-nova"), name, mark), Seen::default(), "the old socket removed");
        assert!(scan(&event(libc::IN_MOVED_TO, "wayland-nova"), name, mark).socket);
        assert!(scan(&event(libc::IN_DELETE, "wayland-nova.alive"), name, mark).mark_gone);
        assert_eq!(scan(&event(libc::IN_CREATE, "wayland-nova.alive"), name, mark), Seen::default(), "a mark made again");
        assert_eq!(scan(&buf[..20], name, mark), Seen::default(), "a cut buffer reads no further");
    }
}
