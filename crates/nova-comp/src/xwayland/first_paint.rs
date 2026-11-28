// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An X11 window shows once its app painted it, not Xwayland's empty
//! buffer before that.
//!
//! Xwayland commits a window as soon as it is mapped, before the app drew:
//! it came up black for a frame or two. KWin freezes the window's commits
//! (`_XWAYLAND_ALLOW_COMMITS`) until the app answers a `_NET_WM_SYNC_REQUEST`
//! (<https://invent.kde.org/plasma/kwin/-/merge_requests/6575>), but Xwayland
//! takes that property only from the window manager's own connection,
//! which is Smithay's and closed to NovaOS. So the same is done from the
//! Wayland side: from the map the window is hidden and hears no frame
//! callback, so after its first, empty commit Xwayland commits nothing
//! more for it; meanwhile the app is asked to paint ([`sync_request`]). Once
//! it answered, callbacks flow again, and the next commit, of the app's
//! drawing, shows the window — and starts its coming in.
//!
//! An app that cannot be asked (no `_NET_WM_SYNC_REQUEST`: Wine, xterm)
//! gets frame callbacks and draws, but its window stays hidden for
//! [`UNASKED_HOLD`] from the map, then shows with what it has: Wine paints a
//! new window white first and the app's drawing comes tens of milliseconds
//! later (Battle.net: three windows, white for two to five frames each as
//! they came in). One that is asked and does not answer by [`NO_ANSWER`]
//! shows what it has then: some toolkits list `_NET_WM_SYNC_REQUEST` and
//! never move their counter, and their windows must not stay hidden for good.

use super::sync_request::{self, Reply};
use crate::state::NovaState;
use smithay::{desktop::Window, reexports::calloop::channel, xwayland::X11Surface};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

/// How long a window that was asked to paint stays hidden without an
/// answer. What it ends is only the holding back: the app goes on drawing,
/// and the window shows with what Xwayland committed of it — as every X11
/// window did before NovaOS waited for the first paint, a frame or two
/// black at worst. A slow machine or an app's long first start that takes
/// longer shows its window that way: no worse than before, and nobody sees
/// more than those frames. An app that answers late (CEF windows of Steam,
/// a toolkit that lists the protocol and never moves its counter) is named
/// in the log with its class. Wine does not list it: its windows are held
/// for [`UNASKED_HOLD`] instead. One second is Mutter's bound for a
/// sync request (`sync_request_timeout`, `src/x11/meta-sync-counter.c`) and
/// Smithay's (`DEFAULT_SYNC_REQUEST_TIMEOUT`, master); KWin waits 10 s
/// (`X11Window::sendSyncRequest`), but its windows are on screen meanwhile.
/// A healthy app answers within a frame or two after it drew.
pub(super) const NO_ANSWER: Duration = Duration::from_secs(1);

/// How long the window of an app that cannot be asked to paint stays
/// hidden from its map: no app says when it drew, so the time is all there
/// is. Wine paints a new window white and the app's drawing follows: 31–50 ms
/// later for Battle.net's sign-in window, 91 ms (110 ms from the map) for its
/// main one, a CEF page drawn without the GPU (a NovaOS of its own,
/// 2026-10-31). Twice that leaves room for a busier machine and a bigger
/// window. What it costs: such a window comes in this much later, once,
/// as it is opened. A slower app shows its white as before, no worse.
/// Menus and tooltips (override-redirect) are never held.
pub(super) const UNASKED_HOLD: Duration = Duration::from_millis(200);

/// Where an X11 window is on its way to its first paint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Paint {
    /// Shown: painted, or nothing to wait for.
    #[default]
    Shown,
    /// Asked to paint (the wait numbered so): hidden, and Xwayland hears
    /// no frame callback for it.
    Asked(u64),
    /// It painted: hidden until Xwayland commits that.
    Painted,
    /// Its app cannot be asked (the wait numbered so): hidden, hearing
    /// frame callbacks, until [`UNASKED_HOLD`] after the map.
    Unasked(u64),
}

impl Paint {
    fn hides(self) -> bool {
        self != Paint::Shown
    }

    fn holds_frames(self) -> bool {
        matches!(self, Paint::Asked(_))
    }

    /// Wait `wait` ended with `answer` (one ended before changes nothing).
    fn answered(self, wait: u64, answer: Reply) -> Paint {
        match self {
            Paint::Asked(w) if w == wait => match answer {
                Reply::Painted => Paint::Painted,
                Reply::CannotAsk => Paint::Unasked(w),
                Reply::NoAnswer => Paint::Shown,
            },
            other => other,
        }
    }

    /// The hold of wait `wait` for an app that cannot be asked is over.
    fn held(self, wait: u64) -> Paint {
        match self {
            Paint::Unasked(w) if w == wait => Paint::Shown,
            other => other,
        }
    }

    /// Xwayland committed the window.
    fn committed(self) -> Paint {
        match self {
            Paint::Painted => Paint::Shown,
            other => other,
        }
    }
}

fn paint(window: &X11Surface) -> Paint {
    window.user_data().get::<Mutex<Paint>>().map_or(Paint::Shown, |p| *p.lock().unwrap_or_else(|e| e.into_inner()))
}

fn set_paint(window: &X11Surface, to: Paint) {
    let cell = window.user_data();
    cell.insert_if_missing_threadsafe(|| Mutex::new(Paint::Shown));
    if let Some(p) = cell.get::<Mutex<Paint>>() {
        *p.lock().unwrap_or_else(|e| e.into_inner()) = to;
    }
}

/// Whether `window` shows: its app drew something in it, and an X11 app
/// painted it (not only Xwayland's first, empty commit).
pub fn drawn(window: &Window) -> bool {
    !window.bbox().is_empty() && !window.x11_surface().is_some_and(|x| paint(x).hides())
}

/// Whether `window` hears frame callbacks: not while its app is asked to
/// paint, so that Xwayland commits nothing more of it until it did.
pub fn hears_frames(window: &Window) -> bool {
    !window.x11_surface().is_some_and(|x| paint(x).holds_frames())
}

/// `window` was committed: whether that showed it (its first paint came).
pub fn committed(window: &Window) -> bool {
    let Some(x11) = window.x11_surface() else { return false };
    let (was, now) = (paint(x11), paint(x11).committed());
    if was != now {
        set_paint(x11, now);
    }
    was.hides() && !now.hides()
}

impl NovaState {
    /// An X11 app's window is mapped: hidden until the app painted it.
    pub fn wait_first_paint(&mut self, window: &X11Surface) {
        let Some((display, cookie)) = self.xwayland.ready_server() else {
            return;
        };
        self.xwayland.paint_waits += 1;
        let wait = self.xwayland.paint_waits;
        set_paint(window, Paint::Asked(wait));
        let (sender, answers) = channel::channel();
        let asked = window.clone();
        // A thread that panicked sends nothing: its channel closes.
        let source = self.loop_handle.insert_source(answers, move |event, _, state| {
            let answer = match event {
                channel::Event::Msg(answer) => answer,
                channel::Event::Closed => Reply::CannotAsk,
            };
            state.first_paint_answered(&asked, wait, answer);
        });
        if let Err(err) = source {
            tracing::warn!(err = %err.error, "cannot wait for an X11 app to paint");
            set_paint(window, Paint::Shown);
            return;
        }
        let asked_at = Instant::now();
        let until = asked_at + NO_ANSWER;
        let late = window.clone();
        let bound = self.loop_handle.insert_source(Timer::from_deadline(until), move |_, _, state| {
            state.first_paint_answered(&late, wait, Reply::NoAnswer);
            TimeoutAction::Drop
        });
        if let Err(err) = bound {
            // Without it the window would wait on the app alone.
            tracing::warn!(err = %err.error, "no bound for an X11 app to paint");
            set_paint(window, Paint::Shown);
            return;
        }
        self.xwayland.paint_asked.insert(wait, asked_at);
        let id = window.window_id();
        if let Err(err) = nova_panic::spawn("x11-first-paint", move || {
            let _ = sender.send(sync_request::ask(display, &cookie, id, until));
        }) {
            tracing::warn!(%err, "no thread to wait for an X11 app to paint");
            set_paint(window, Paint::Shown);
        }
    }

    fn first_paint_answered(&mut self, window: &X11Surface, wait: u64, answer: Reply) {
        // The first answer of a wait ends it; its bound fires last of all.
        let asked_at = self.xwayland.paint_asked.remove(&wait);
        let (was, now) = (paint(window), paint(window).answered(wait, answer));
        if was == now {
            return;
        }
        let after_ms = asked_at.map_or(0, |at| at.elapsed().as_millis());
        if answer == Reply::NoAnswer {
            tracing::info!(window = window.window_id(), class = %window.class(), ?answer, after_ms, "an X11 app did not answer the sync request: its window shows as it is");
        } else {
            tracing::debug!(window = window.window_id(), ?answer, after_ms, "X11 app asked to paint");
        }
        set_paint(window, now);
        if now == Paint::Unasked(wait) {
            self.hold_unasked(window, wait, asked_at.map_or_else(Instant::now, |at| at + UNASKED_HOLD));
        }
        let Some(w) = self.wm.windows().map(|(_, w)| w).find(|w| w.x11_surface() == Some(window)).cloned() else { return };
        if now.hides() {
            // Xwayland may be waiting for the callback held back since its
            // first commit: the one with the app's drawing comes after it.
            let time = self.start.elapsed();
            let outputs = self.wm.space().outputs_for_element(&w);
            let outputs = if outputs.is_empty() { self.wm.space().outputs().cloned().collect() } else { outputs };
            for output in outputs {
                w.send_frame(&output, time, Some(Duration::ZERO), |_, _| Some(output.clone()));
            }
        } else {
            // What it committed meanwhile is all there will be.
            self.frame.redraw(crate::frame::clock::Redraw::Windows);
        }
    }

    /// The window of an app that cannot be asked shows `until`, with what
    /// it drew by then.
    fn hold_unasked(&mut self, window: &X11Surface, wait: u64, until: Instant) {
        let held = window.clone();
        let timer = self.loop_handle.insert_source(Timer::from_deadline(until), move |_, _, state| {
            let (was, now) = (paint(&held), paint(&held).held(wait));
            // A window gone meanwhile (unmapped, destroyed) has nothing to show.
            if was != now && state.wm.x11_window(&held).is_some() {
                tracing::debug!(window = held.window_id(), class = %held.class(), "X11 app that cannot be asked: its window shows");
                set_paint(&held, now);
                state.frame.redraw(crate::frame::clock::Redraw::Windows);
            }
            TimeoutAction::Drop
        });
        if let Err(err) = timer {
            // Without it the window would stay hidden.
            tracing::warn!(err = %err.error, "no end to holding an X11 window back");
            set_paint(window, Paint::Shown);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_shows_once_xwayland_commits_what_its_app_painted() {
        let asked = Paint::Asked(3);
        assert!(asked.hides() && asked.holds_frames());
        // Xwayland's first, empty commit shows nothing.
        assert_eq!(asked.committed(), asked);
        let painted = asked.answered(3, Reply::Painted);
        assert_eq!(painted, Paint::Painted);
        assert!(painted.hides() && !painted.holds_frames());
        assert_eq!(painted.committed(), Paint::Shown);
        assert!(!Paint::Shown.hides() && !Paint::Shown.holds_frames());
    }

    #[test]
    fn a_window_that_cannot_be_asked_is_held_then_shows_what_it_has() {
        let unasked = Paint::Asked(1).answered(1, Reply::CannotAsk);
        assert_eq!(unasked, Paint::Unasked(1));
        // Hidden, but its app hears frame callbacks and draws meanwhile.
        assert!(unasked.hides() && !unasked.holds_frames());
        // Its commits do not show it: Wine's white is committed too.
        assert_eq!(unasked.committed(), unasked);
        // Nor does the bound for an answer, which it already gave.
        assert_eq!(unasked.answered(1, Reply::NoAnswer), unasked);
        assert_eq!(unasked.held(1), Paint::Shown);
        // The end of another wait's hold changes nothing.
        assert_eq!(Paint::Unasked(2).held(1), Paint::Unasked(2));
        assert_eq!(Paint::Asked(1).held(1), Paint::Asked(1));
        assert_eq!(Paint::Painted.held(1), Paint::Painted);
    }

    #[test]
    fn a_window_whose_app_does_not_answer_shows_by_the_bound() {
        assert_eq!(Paint::Asked(1).answered(1, Reply::NoAnswer), Paint::Shown);
        // An answer that came first stands: the bound then changes nothing.
        assert_eq!(Paint::Painted.answered(1, Reply::NoAnswer), Paint::Painted);
    }

    #[test]
    fn an_earlier_wait_ending_changes_nothing() {
        assert_eq!(Paint::Asked(2).answered(1, Reply::Painted), Paint::Asked(2));
        assert_eq!(Paint::Asked(2).answered(1, Reply::CannotAsk), Paint::Asked(2));
        assert_eq!(Paint::Shown.answered(2, Reply::Painted), Paint::Shown);
        assert_eq!(Paint::Painted.answered(2, Reply::CannotAsk), Paint::Painted);
    }
}
