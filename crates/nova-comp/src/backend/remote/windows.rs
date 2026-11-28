// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which surfaces the client has (windows' roots, their subsurfaces and
//! popups: [`super::tree`]), and when each may be copied, sent and drawn
//! again: the rules of the feed (`nova_remote_feed`) per surface, as a
//! state machine without Wayland. The adapter asks it and does what it says.
//!
//! - A commit marks the window dirty; it is copied when it is not busy (a
//!   copy, or the daemon reading the last one) and the client shows it.
//!   Commits that come meanwhile are one copy later: the damage since the
//!   last copied commit covers them all.
//! - A window hears no frame callbacks while its client has not presented
//!   the last commit sent, while the client hides it, or while no client is
//!   attached ([`Windows::held`]): it draws no faster than the client shows.
//!   Once the daemon allows frames ahead (`ToCompositor::Allow`), the window
//!   is held only when its next commit would go past what is allowed.
//! - A NovaOS program may send its window as a scene (nova-remote-scene-v1)
//!   while the client draws programs and shows the window: it is told
//!   `wanted` or `unwanted` ([`Windows::asks`]), and a commit tagged with
//!   its scene frame takes the window's next serial as a copy would
//!   ([`Windows::scene_frame`]). The mode changes on that commit; the
//!   first pixel copy after a scene is whole, and a pixel copy still on
//!   the copier then is not sent. A commit tagged on the socket of an
//!   older `wanted` is shown to nobody.
//! - While the session is locked ([`Windows::lock`]) nothing of the windows
//!   goes: no copy, no scene; unlocked, every shown window goes whole.

use nova_core::WindowId;
use nova_remote_feed::{Features, Mirror, ToDaemon};
use nova_remote_protocol::{scene::local::Draws, surface::{Rect, SurfaceId}};
use smithay::backend::renderer::utils::CommitCounter;
use std::{
    collections::HashMap,
    io,
    os::{fd::OwnedFd, unix::net::UnixStream},
};

/// A window's surface on the wire: its id in the desktop.
pub(crate) fn surface_id(id: WindowId) -> SurfaceId {
    SurfaceId(id.0)
}

/// What a window's buffer is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shape {
    pub width: u32,
    pub height: u32,
    /// XRGB: the alpha bytes mean nothing.
    pub opaque: bool,
    pub scale: f64,
}

#[derive(Debug)]
struct Win {
    /// `None` while away on the copier, or before the first copy.
    mirror: Option<Mirror>,
    /// What the daemon was told the window is.
    told: Option<Shape>,
    /// The last commit sent, and the last the client presented.
    serial: u64,
    presented: u64,
    visible: bool,
    /// The serial of the copy on the copier, or of the last one while the
    /// daemon reads it: scene frames move `serial` on meanwhile.
    copy: Option<u64>,
    /// The last commit sent was a scene frame.
    scene: bool,
    /// Committed since the last copy.
    dirty: bool,
    /// The last commit copied: damage since it is what changed.
    since: Option<CommitCounter>,
    /// The highest serial the daemon allows (`Allow`); `None`: the old
    /// rule, held until the last commit sent is presented.
    up_to: Option<u64>,
}

impl Win {
    fn new() -> Self {
        Self { mirror: None, told: None, serial: 0, presented: 0, visible: true, copy: None, scene: false, dirty: false, since: None, up_to: None }
    }
}

/// What a window's program is to hear of its scene (nova-remote-scene-v1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    /// Send the window as a scene: a new socket pair ([`scene_pair`]), the
    /// program's end in `wanted(fd)`, the daemon's with `ToDaemon::Scene`.
    Wanted(SurfaceId),
    /// Back to pixels: `unwanted`.
    Unwanted(SurfaceId),
}

/// The socket pair of a scene wanted of window `id`: the program's end, and
/// the daemon's message with the daemon's end.
pub(super) fn scene_pair(id: SurfaceId) -> io::Result<(OwnedFd, ToDaemon, OwnedFd)> {
    let (app, daemon) = UnixStream::pair()?;
    let kind = nova_remote_protocol::scene::Lenient::Known(nova_remote_feed::SceneKind::App);
    Ok((app.into(), ToDaemon::Scene { id, kind }, daemon.into()))
}

/// A copy to make: the window's memory goes to the copier and comes back.
#[derive(Debug)]
pub(super) struct Copy {
    pub id: SurfaceId,
    pub serial: u64,
    pub mirror: Mirror,
    /// Copy every row, not only the damage: the memory is new.
    pub whole: bool,
}

#[derive(Debug, Default)]
pub(super) struct Windows {
    wins: HashMap<SurfaceId, Win>,
    attached: bool,
    /// The attached client draws programs and the daemon takes their scenes.
    apps: bool,
    /// Windows whose program made a scene object, with the number of
    /// `wanted` its object was sent (its epoch); kept across clients.
    scened: HashMap<SurfaceId, u32>,
    /// Windows whose program was told `wanted` and not `unwanted` since,
    /// with the epoch of that `wanted` (0: it never reached the program).
    wanted: HashMap<SurfaceId, u32>,
    /// What programs are to hear, in order.
    asks: Vec<Ask>,
    /// The session is locked: the session's, kept across clients.
    locked: bool,
}

impl Windows {
    pub fn attached(&self) -> bool {
        self.attached
    }

    /// `id` committed; whether a copy may start now.
    pub fn committed(&mut self, id: SurfaceId) -> bool {
        let attached = self.attached && !self.locked;
        let win = self.wins.entry(id).or_insert_with(Win::new);
        win.dirty = true;
        let start = attached && win.visible && win.copy.is_none();
        self.want(id);
        start
    }

    /// The commit the last copy of `id` was made from.
    pub fn since(&self, id: SurfaceId) -> Option<CommitCounter> {
        self.wins.get(&id).and_then(|w| w.since)
    }

    /// Start a copy of `id`, whose buffer is `shape` at commit `commit`:
    /// a new memory first if the window is new or changed size (its
    /// `Surface` message goes to `out`). `None` when it may not start now.
    pub fn begin(&mut self, id: SurfaceId, shape: Shape, commit: CommitCounter, out: &mut Vec<(ToDaemon, Option<OwnedFd>)>) -> io::Result<Option<Copy>> {
        let attached = self.attached && !self.locked;
        let Some(win) = self.wins.get_mut(&id).filter(|w| attached && w.visible && w.copy.is_none() && w.dirty) else { return Ok(None) };
        let mut whole = false;
        if win.told != Some(shape) || win.mirror.is_none() {
            let mirror = Mirror::create(shape.width, shape.height)?;
            let fd = mirror.fd().try_clone_to_owned()?;
            out.push((ToDaemon::Surface { id, width: shape.width, height: shape.height, scale: shape.scale, opaque: shape.opaque }, Some(fd)));
            win.mirror = Some(mirror);
            win.told = Some(shape);
            whole = true;
        }
        let Some(mirror) = win.mirror.take() else { return Ok(None) };
        win.serial += 1;
        if win.scene {
            tracing::info!(id = id.0, serial = win.serial, "remote: the window is pixels again from this commit");
            win.scene = false;
            whole = true;
        }
        win.copy = Some(win.serial);
        win.dirty = false;
        win.since = Some(commit);
        Ok(Some(Copy { id, serial: win.serial, mirror, whole }))
    }

    /// The copier is done with commit `serial` of `id`: its memory is back,
    /// and the daemon hears what changed. A failed copy sends nothing and
    /// holds the window no longer.
    pub fn copied(&mut self, id: SurfaceId, serial: u64, mirror: Mirror, damage: Option<Vec<Rect>>) -> Option<ToDaemon> {
        let win = self.wins.get_mut(&id).filter(|w| w.copy == Some(serial))?;
        if win.told.is_some_and(|t| (t.width, t.height) == (mirror.width, mirror.height)) {
            win.mirror = Some(mirror);
        }
        // The window switched to its scene meanwhile: the daemon, past the
        // switch, would wait for the Read of a commit below it.
        if win.scene && damage.is_some() {
            tracing::debug!(id = id.0, serial, scene = win.serial, "remote: a pixel copy late for the scene is not sent");
        }
        if self.locked && damage.is_some() {
            tracing::debug!(id = id.0, serial, "remote: a copy back while the session is locked is not sent");
        }
        match damage {
            Some(damage) if self.attached && !self.locked && !win.scene => Some(ToDaemon::Commit { id, serial, damage }),
            _ => {
                win.copy = None;
                win.presented = win.presented.max(serial);
                // The daemon never heard of `serial`: it took none of what
                // the daemon allows.
                if let Some(up_to) = &mut win.up_to {
                    *up_to = (*up_to).max(serial + 1);
                }
                None
            }
        }
    }

    /// The daemon read commit `serial` of `id`; whether to copy it again now.
    pub fn read(&mut self, id: SurfaceId, serial: u64) -> bool {
        let attached = self.attached && !self.locked;
        match self.wins.get_mut(&id).filter(|w| w.copy == Some(serial)) {
            Some(win) => {
                win.copy = None;
                attached && win.visible && win.dirty
            }
            None => false,
        }
    }

    /// The client presented commit `serial` of `id`; whether the window may
    /// draw again now (it was held until this).
    pub fn presented(&mut self, id: SurfaceId, serial: u64) -> bool {
        let was = self.held(id);
        let Some(win) = self.wins.get_mut(&id) else { return false };
        win.presented = win.presented.max(serial.min(win.serial));
        was && !self.held(id)
    }

    /// The client shows `id` or not; (whether it may draw now, whether to
    /// copy it now).
    pub fn visible(&mut self, id: SurfaceId, visible: bool) -> (bool, bool) {
        let Some(win) = self.wins.get_mut(&id) else { return (false, false) };
        let before = win.visible;
        win.visible = visible;
        let start = visible && !before && win.dirty && win.copy.is_none() && self.attached && !self.locked;
        if visible {
            self.want(id);
        } else {
            self.unwant(id);
        }
        (visible && !before && !self.held(id), start)
    }

    /// The client lost its copy of `id`: the next copy is whole.
    pub fn resend(&mut self, id: SurfaceId) -> bool {
        let attached = self.attached && !self.locked;
        let Some(win) = self.wins.get_mut(&id) else { return false };
        win.told = None;
        win.since = None;
        // A scene window's pixels go only once its program draws them.
        win.dirty |= !win.scene;
        attached && win.visible && win.copy.is_none() && win.dirty
    }

    /// The daemon lets `id` commit up to serial `up_to`
    /// (`ToCompositor::Allow`); whether the window may draw again now (it
    /// was held until this). An older `up_to` changes nothing.
    pub fn allow(&mut self, id: SurfaceId, up_to: u64) -> bool {
        let was = self.held(id);
        let Some(win) = self.wins.get_mut(&id) else { return false };
        win.up_to = Some(win.up_to.map_or(up_to, |u| u.max(up_to)));
        was && !self.held(id)
    }

    /// Whether the server has `id` for the client.
    pub fn knows(&self, id: SurfaceId) -> bool {
        self.wins.contains_key(&id)
    }

    /// Whether `id` hears no frame callbacks now. Under an `Allow`, a
    /// commit waiting for its copy counts: it will be the next serial.
    pub fn held(&self, id: SurfaceId) -> bool {
        match self.wins.get(&id) {
            Some(win) => {
                !self.attached
                    || !win.visible
                    || match win.up_to {
                        Some(up_to) => win.serial + u64::from(win.dirty) >= up_to,
                        None => win.presented < win.serial,
                    }
            }
            None => !self.attached,
        }
    }

    /// A client attached: every window is sent again, whole; the ones to
    /// copy now.
    /// Every program told `wanted` hears `unwanted`: the new client gets
    /// scenes anew once [`Self::scenes`] says it draws them.
    pub fn attach(&mut self, windows: impl IntoIterator<Item = SurfaceId>) -> Vec<SurfaceId> {
        self.unwant_all();
        self.attached = true;
        self.wins.clear();
        let ids: Vec<SurfaceId> = windows.into_iter().collect();
        for &id in &ids {
            let mut win = Win::new();
            win.dirty = true;
            self.wins.insert(id, win);
        }
        if self.locked {
            return Vec::new();
        }
        ids
    }

    /// No client: nothing is copied and every window waits.
    pub fn detach(&mut self) {
        self.unwant_all();
        self.attached = false;
        self.wins.clear();
    }

    /// `id` is gone (or shows no buffer): the daemon hears it if it knew
    /// it; its program, if it sent a scene, hears `unwanted`.
    pub fn gone(&mut self, id: SurfaceId) -> Option<ToDaemon> {
        self.unwant(id);
        let win = self.wins.remove(&id)?;
        (self.attached && (win.told.is_some() || win.scene)).then_some(ToDaemon::Gone { id })
    }

    /// What the attached client draws and what the daemon takes, told after
    /// every `attach`: a program's window goes as a scene only while the
    /// client draws programs (`Draws.apps`) and the daemon takes them
    /// (`Features.scenes`).
    pub fn scenes(&mut self, draws: Draws, daemon: Features) {
        self.apps = self.attached && draws.apps && daemon.scenes;
        let mut ids: Vec<SurfaceId> = if self.apps { self.wins.keys().copied().collect() } else { self.wanted.keys().copied().collect() };
        ids.sort();
        for id in ids {
            if self.apps {
                self.want(id);
            } else {
                self.unwant(id);
            }
        }
    }

    /// The program of window `id` made its scene object (`get_scene`); it
    /// is kept while no client is attached.
    pub fn scene_made(&mut self, id: SurfaceId) {
        self.scened.entry(id).or_insert(0);
        self.want(id);
    }

    /// The program destroyed its scene object: pixels for good, and
    /// nothing more to tell it.
    pub fn scene_dropped(&mut self, id: SurfaceId) {
        self.scened.remove(&id);
        self.wanted.remove(&id);
    }

    /// What programs are to hear since this was last asked, in order.
    pub fn asks(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.asks)
    }

    /// Whether the last commit `id` sent was a scene frame.
    pub fn is_scene(&self, id: SurfaceId) -> bool {
        self.wins.get(&id).is_some_and(|w| w.scene)
    }

    /// `id` committed its program's scene frame `seq`, sent on the socket of
    /// the program's `epoch`-th `wanted` (`frame(seq, epoch)` on the
    /// commit): the window's next serial, which the daemon hears with
    /// `seq`. `None`: no daemon is to hear it; a frame of an older `wanted`
    /// ([`Self::older`]) never comes on the new socket.
    pub fn scene_frame(&mut self, id: SurfaceId, seq: u32, epoch: u32) -> Option<ToDaemon> {
        if !self.attached || self.locked {
            return None;
        }
        let now = *self.wanted.get(&id)?;
        if now != epoch {
            tracing::debug!(id = id.0, seq, epoch, now, "remote: a scene frame of an older wanted, shown to nobody");
            return None;
        }
        let win = self.wins.get_mut(&id)?;
        win.serial += 1;
        // The scene is newer than any pixels waiting for their copy.
        win.dirty = false;
        if !win.scene {
            tracing::info!(id = id.0, serial = win.serial, "remote: the window is a scene from this commit");
            win.scene = true;
        }
        tracing::debug!(id = id.0, serial = win.serial, seq, "remote: SceneCommit");
        Some(ToDaemon::SceneCommit { id, serial: win.serial, seq })
    }

    /// Whether a commit of `id` tagged with `epoch` is a frame of an older
    /// `wanted` than the one its program was told last: its pixels are no
    /// frame either, and its frame callback goes at once.
    pub fn older(&self, id: SurfaceId, epoch: u32) -> bool {
        self.attached && self.wanted.get(&id).is_some_and(|&now| now != epoch)
    }

    /// The last `wanted` of `id` reached its program (`sent`) or not (no
    /// socket pair): one that did not is not counted, and no commit is a
    /// scene frame until the next.
    pub fn told(&mut self, id: SurfaceId, sent: bool) {
        let Some(count) = self.scened.get_mut(&id) else { return };
        if !sent {
            *count = count.wrapping_sub(1);
        }
        let count = *count;
        if let Some(now) = self.wanted.get_mut(&id) {
            *now = if sent { count } else { 0 };
        }
    }

    /// `wanted` for `id`, if its program made a scene object, the client
    /// draws programs and shows the window, and it was not told so yet.
    fn want(&mut self, id: SurfaceId) {
        let shown = self.wins.get(&id).is_some_and(|w| w.visible);
        if !(self.attached && self.apps && shown) || self.locked || self.wanted.contains_key(&id) {
            return;
        }
        let Some(count) = self.scened.get_mut(&id) else { return };
        *count = count.wrapping_add(1);
        tracing::debug!(id = id.0, epoch = *count, "remote: scene wanted");
        self.wanted.insert(id, *count);
        self.asks.push(Ask::Wanted(id));
    }

    /// `unwanted` for `id`, if it was told `wanted`.
    fn unwant(&mut self, id: SurfaceId) {
        if self.wanted.remove(&id).is_some() {
            tracing::debug!(id = id.0, "remote: scene unwanted");
            self.asks.push(Ask::Unwanted(id));
        }
    }

    /// The session is locked (`locked`, the lock hides the desktop) or
    /// not; the windows to copy now, whole (on unlocking). Called on every
    /// draw and commit: the same state twice changes nothing. Locked, every
    /// program told `wanted` hears `unwanted`; unlocked, they are wanted
    /// again on a new socket.
    pub fn lock(&mut self, locked: bool) -> Vec<SurfaceId> {
        if self.locked == locked {
            return Vec::new();
        }
        self.locked = locked;
        let mut ids: Vec<SurfaceId> = self.wins.keys().copied().collect();
        ids.sort();
        if locked {
            tracing::info!(windows = ids.len(), "remote: the session is locked; no window goes to the client until it is unlocked");
            let mut wanted: Vec<SurfaceId> = self.wanted.keys().copied().collect();
            wanted.sort();
            for id in wanted {
                self.unwant(id);
            }
            return Vec::new();
        }
        tracing::info!(windows = ids.len(), "remote: the session is unlocked; every shown window goes again whole");
        let attached = self.attached;
        let mut start = Vec::new();
        for &id in &ids {
            let Some(win) = self.wins.get_mut(&id) else { continue };
            win.told = None;
            win.since = None;
            // A scene window's pixels go only once its program draws them.
            win.dirty |= !win.scene;
            if attached && win.visible && win.copy.is_none() && win.dirty {
                start.push(id);
            }
            self.want(id);
        }
        start
    }

    fn unwant_all(&mut self) {
        let mut ids: Vec<SurfaceId> = self.wanted.keys().copied().collect();
        ids.sort();
        for id in ids {
            self.unwant(id);
        }
        self.apps = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHAPE: Shape = Shape { width: 4, height: 2, opaque: true, scale: 1.0 };
    const W: SurfaceId = SurfaceId(7);

    fn begin(w: &mut Windows) -> (Option<Copy>, Vec<(ToDaemon, Option<OwnedFd>)>) {
        let mut out = Vec::new();
        let copy = w.begin(W, SHAPE, CommitCounter::default(), &mut out).unwrap();
        (copy, out)
    }

    #[test]
    fn no_client_holds_every_window_and_copies_nothing() {
        let mut w = Windows::default();
        assert!(w.held(W), "a window not seen yet waits too");
        assert!(!w.committed(W));
        assert!(begin(&mut w).0.is_none());
    }

    #[test]
    fn a_window_draws_again_once_its_commit_is_presented() {
        let mut w = Windows::default();
        assert_eq!(w.attach([W]), [W]);
        assert!(!w.held(W), "nothing sent yet");
        let (copy, out) = begin(&mut w);
        let copy = copy.unwrap();
        assert!(copy.whole && copy.serial == 1);
        assert!(matches!(out.as_slice(), [(ToDaemon::Surface { width: 4, height: 2, .. }, Some(_))]));
        assert!(w.held(W), "sent, not shown");
        // Commits meanwhile wait for the copy before.
        assert!(!w.committed(W));
        assert!(begin(&mut w).0.is_none(), "busy");
        let commit = w.copied(W, 1, copy.mirror, Some(vec![Rect::new(0, 0, 4, 2)]));
        assert!(matches!(commit, Some(ToDaemon::Commit { serial: 1, .. })));
        assert!(w.read(W, 1), "dirty since: copy again");
        let (again, out) = begin(&mut w);
        let again = again.unwrap();
        assert!(!again.whole && out.is_empty(), "the same memory");
        assert!(!w.presented(W, 1), "still one to show");
        w.copied(W, 2, again.mirror, Some(vec![]));
        assert!(w.presented(W, 2));
        assert!(!w.held(W));
        assert!(!w.presented(W, 2), "once");
    }

    #[test]
    fn a_hidden_window_waits_and_is_copied_when_shown() {
        let mut w = Windows::default();
        w.attach([W]);
        assert_eq!(w.visible(W, false), (false, false));
        assert!(w.held(W));
        assert!(!w.committed(W));
        assert_eq!(w.visible(W, true), (true, true));
    }

    #[test]
    fn a_new_size_is_new_memory_and_a_failed_copy_holds_nothing() {
        let mut w = Windows::default();
        w.attach([W]);
        let copy = begin(&mut w).0.unwrap();
        assert!(w.copied(W, 1, copy.mirror, None).is_none());
        assert!(!w.held(W), "a copy that failed does not hold the window");
        w.committed(W);
        let mut out = Vec::new();
        let bigger = Shape { width: 8, ..SHAPE };
        let copy = w.begin(W, bigger, CommitCounter::default(), &mut out).unwrap().unwrap();
        assert!(copy.whole && out.len() == 1);
        assert_eq!(copy.mirror.width, 8);
    }

    #[test]
    fn detaching_forgets_and_gone_tells_only_what_the_daemon_knew() {
        let mut w = Windows::default();
        w.attach([W, SurfaceId(8)]);
        begin(&mut w);
        assert!(matches!(w.gone(W), Some(ToDaemon::Gone { .. })));
        assert!(w.gone(SurfaceId(8)).is_none(), "never sent");
        w.detach();
        assert!(w.held(W));
        assert!(!w.attached());
    }

    // ---- T16: frames ahead by the daemon's `Allow{id, up_to}` ----

    #[test]
    fn release_up_to() {
        let mut w = Windows::default();
        w.attach([W]);
        let copy = begin(&mut w).0.unwrap();
        assert!(matches!(w.copied(W, 1, copy.mirror, Some(vec![Rect::new(0, 0, 4, 2)])), Some(ToDaemon::Commit { serial: 1, .. })));
        assert!(w.held(W), "commit 1 sent, no Allow yet: the old rule holds it");

        assert!(w.allow(W, 3), "Allow{{up_to: 3}} with serial 1: the window draws again now, before 1 is presented");
        assert!(!w.held(W), "serial 1 < up_to 3: the window hears frame callbacks");
        // A commit while the daemon still reads 1 waits for its copy: it
        // will be serial 2, still under 3.
        assert!(!w.committed(W), "busy: the copy waits for Read");
        assert!(!w.held(W), "a commit waiting for its copy will be 2, under up_to 3: the window may draw on");
        assert!(w.read(W, 1), "dirty since: copy now");
        let copy = begin(&mut w).0.unwrap();
        assert_eq!(copy.serial, 2);
        assert!(!w.held(W), "serial 2 < up_to 3");
        w.copied(W, 2, copy.mirror, Some(vec![]));
        // The next commit waits for its copy and will be 3 = up_to.
        w.committed(W);
        assert!(w.held(W), "a commit waiting for its copy counts: it will be serial 3 = up_to, a further frame would go past the Allow");
        // Presented no longer lets it past `up_to`: the daemon decides.
        assert!(!w.presented(W, 2), "under Allow, Presented must not release a window at up_to");
        assert!(w.held(W), "under Allow, Presented must not release a window at up_to");
        // An older or the same Allow changes nothing; up_to never goes down.
        assert!(!w.allow(W, 2), "a stale Allow (2 < 3) releases nothing");
        assert!(!w.allow(W, 3), "the same Allow twice releases once");
        assert!(w.held(W));
        assert!(w.allow(W, 4), "Allow{{up_to: 4}}: the window draws again");
        assert!(!w.held(W));
        assert!(!w.allow(W, 2), "a stale Allow does not take back 4");
        assert!(!w.held(W), "a stale Allow does not take back 4");

        // Hidden, it waits whatever the Allow; shown again, it draws.
        assert_eq!(w.visible(W, false), (false, false));
        assert!(w.held(W), "a hidden window hears no frame callbacks, Allow or not");
        assert!(!w.allow(W, 9), "an Allow does not release a hidden window");
        assert!(w.held(W));
        assert!(w.visible(W, true).0, "shown again under up_to 9: it draws now");
        assert!(!w.held(W));

        // An Allow for a window the compositor does not have is dropped.
        assert!(!w.allow(SurfaceId(99), 5));
        assert!(w.gone(SurfaceId(99)).is_none(), "an Allow made no window");
    }

    /// A copy that failed never reaches the daemon, which will never allow
    /// past it: the window must not wait for an Allow nobody sends.
    #[test]
    fn a_failed_copy_under_allow_holds_nothing() {
        let mut w = Windows::default();
        w.attach([W]);
        let copy = begin(&mut w).0.unwrap();
        assert!(w.copied(W, 1, copy.mirror, Some(vec![])).is_some());
        assert!(w.allow(W, 2));
        w.read(W, 1);
        w.committed(W);
        let copy = begin(&mut w).0.unwrap();
        assert_eq!(copy.serial, 2);
        assert!(w.held(W), "serial 2 = up_to 2");
        assert!(w.copied(W, 2, copy.mirror, None).is_none(), "a failed copy sends nothing");
        assert!(!w.held(W), "the failed copy 2 never reached the daemon: the window stands for good waiting for Allow{{up_to: 3}}");
    }

    #[test]
    fn old_rule_without_allow() {
        let mut w = Windows::default();
        w.attach([W, SurfaceId(8)]);
        let copy = begin(&mut w).0.unwrap();
        w.copied(W, 1, copy.mirror, Some(vec![]));
        // Another window's Allow does not touch W.
        w.allow(SurfaceId(8), 5);
        assert!(w.held(W), "no Allow for W: sent and not presented, it waits");
        assert!(w.presented(W, 1), "no Allow: Presented releases, as before");
        assert!(!w.held(W));

        // W had an Allow; a new daemon (maybe an old one) attaches: W is on
        // the old rule again until that daemon allows.
        w.allow(W, 5);
        w.detach();
        w.attach([W]);
        let copy = begin(&mut w).0.unwrap();
        assert_eq!(copy.serial, 1, "a new client: serials from 1");
        w.copied(W, 1, copy.mirror, Some(vec![]));
        assert!(w.held(W), "after a new attach the old Allow (5) is forgotten: commit 1 sent, not presented — held");
        assert!(w.presented(W, 1));
        assert!(!w.held(W));
    }

    // ---- T35: programs' scenes (nova-remote-scene-v1) ----

    /// A window whose lines the log checks pick by its number.
    const S: SurfaceId = SurfaceId(4242);
    const V: SurfaceId = SurfaceId(4243);
    /// Nothing asked of any program.
    const NONE: [Ask; 0] = [];

    /// A client that draws programs' scenes, and a daemon that takes them.
    fn apps() -> (Draws, Features) {
        (Draws { apps: true, ..Draws::default() }, Features { scenes: true, ..Features::default() })
    }

    /// Such a client attached with `ids`, each with its scene object; what
    /// the programs were asked so far is returned, not checked.
    fn scened(ids: &[SurfaceId]) -> (Windows, Vec<Ask>) {
        let mut w = Windows::default();
        w.attach(ids.iter().copied());
        let (draws, daemon) = apps();
        w.scenes(draws, daemon);
        for &id in ids {
            w.scene_made(id);
        }
        let asked = w.asks();
        (w, asked)
    }

    fn begin_of(w: &mut Windows, id: SurfaceId) -> Option<Copy> {
        w.begin(id, SHAPE, CommitCounter::default(), &mut Vec::new()).unwrap()
    }

    /// The logs `f` writes, every level (as `input::tests::logs`).
    fn logs(f: impl FnOnce()) -> String {
        use std::sync::{Arc, Mutex};
        #[derive(Clone)]
        struct Buf(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Buf {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        // tracing caches each callsite's interest for the process: a global
        // default that wants everything keeps it from caching "never".
        static QUIET_DEFAULT: std::sync::Once = std::sync::Once::new();
        QUIET_DEFAULT.call_once(|| {
            let _ = tracing::subscriber::set_global_default(tracing_subscriber::registry());
        });
        let buf = Buf(Arc::new(Mutex::new(Vec::new())));
        let writer = buf.clone();
        // No time stamps: the checks read the numbers in a line.
        let subscriber =
            tracing_subscriber::fmt().with_writer(move || writer.clone()).with_ansi(false).without_time().with_max_level(tracing::Level::TRACE).finish();
        tracing::subscriber::with_default(subscriber, || {
            tracing::callsite::rebuild_interest_cache();
            f()
        });
        let out = buf.0.lock().unwrap().clone();
        String::from_utf8(out).unwrap()
    }

    /// The lines of `level` about window `id` (its number in the line).
    fn about<'a>(said: &'a str, level: &str, id: SurfaceId) -> Vec<&'a str> {
        said.lines().filter(|l| l.contains(level) && numbers(l).contains(&id.0)).collect()
    }

    /// The whole numbers in `line`.
    fn numbers(line: &str) -> Vec<u64> {
        line.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect()
    }

    /// Program windows go as scenes only to a client that draws them, through
    /// a daemon that takes them, and only while the client shows them.
    #[test]
    fn wanted_only_with_apps_and_visible() {
        let (draws, daemon) = apps();
        let without = [
            (Draws::default(), daemon, "a client without Draws.apps"),
            (draws, Features::default(), "a daemon without Features.scenes (an older one)"),
            (Draws::default(), Features::default(), "neither"),
        ];
        for (d, f, what) in without {
            let mut w = Windows::default();
            w.attach([S]);
            w.scenes(d, f);
            w.scene_made(S);
            assert_eq!(w.asks(), NONE, "{what}: the window stays pixels, its program hears nothing");
        }

        let mut w = Windows::default();
        let said = logs(|| {
            // Made with no client: kept until one that draws programs comes.
            w.scene_made(S);
            assert_eq!(w.asks(), NONE, "no client attached: nobody wants a scene");
            w.attach([S]);
            w.scenes(draws, daemon);
            assert_eq!(w.asks(), [Ask::Wanted(S)], "client with Draws.apps, daemon with scenes, window shown: wanted");
            w.scenes(draws, daemon);
            assert_eq!(w.asks(), NONE, "told again: wanted once");

            // Hidden: back to pixels; shown again: wanted with a new socket.
            w.visible(S, false);
            assert_eq!(w.asks(), [Ask::Unwanted(S)], "the client hides the window: unwanted");
            w.visible(S, false);
            assert_eq!(w.asks(), NONE, "hidden twice: unwanted once");
            w.visible(S, true);
            assert_eq!(w.asks(), [Ask::Wanted(S)], "shown again: wanted again, with a new socket");

            // The client left.
            w.detach();
            assert_eq!(w.asks(), [Ask::Unwanted(S)], "the client left: unwanted");
        });
        assert!(
            about(&said, "DEBUG", S).iter().any(|l| l.to_lowercase().contains("unwanted")),
            "debug: unwanted, with the window: {said}"
        );
        assert!(
            about(&said, "DEBUG", S).iter().any(|l| l.to_lowercase().replace("unwanted", "").contains("wanted")),
            "debug: wanted, with the window: {said}"
        );

        // Only the shown windows of those with a scene object.
        let mut w = Windows::default();
        w.attach([S, V, W]);
        w.visible(V, false);
        w.scene_made(S);
        w.scene_made(V);
        w.scenes(draws, daemon);
        assert_eq!(w.asks(), [Ask::Wanted(S)], "V is hidden, W's program made no scene object");
        w.visible(V, true);
        assert_eq!(w.asks(), [Ask::Wanted(V)], "V shown: wanted");

        // A program asks for its scene before its window's first commit.
        let mut w = Windows::default();
        w.attach([]);
        w.scenes(draws, daemon);
        w.scene_made(S);
        let mut asked = w.asks();
        w.committed(S);
        asked.extend(w.asks());
        assert_eq!(asked, [Ask::Wanted(S)], "a scene asked for before the first commit is wanted once the window is there");

        // A destroyed scene object hears nothing more.
        let (mut w, _) = scened(&[S]);
        w.scene_dropped(S);
        w.visible(S, false);
        w.visible(S, true);
        w.detach();
        assert_eq!(w.asks(), NONE, "the program destroyed its scene object: nothing is sent to it");

        // The socket pair: the program's end and the daemon's are one socket.
        let (app, msg, theirs) = scene_pair(S).expect("a socket pair for the scene of S");
        assert_eq!(
            msg,
            ToDaemon::Scene { id: S, kind: nova_remote_protocol::scene::Lenient::Known(nova_remote_feed::SceneKind::App) },
            "the daemon hears whose scene comes on its end"
        );
        use std::io::{Read as _, Write as _};
        let (mut app, mut theirs) = (std::os::unix::net::UnixStream::from(app), std::os::unix::net::UnixStream::from(theirs));
        app.write_all(b"hello").unwrap();
        let mut got = [0u8; 5];
        theirs.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"hello", "what the program writes on its end reaches the daemon's");
    }

    /// Another client takes the session over (`Attached` again, no
    /// `Detached` between): if it draws no programs, no window stays a scene.
    #[test]
    fn taken_over_drops_scene_mode() {
        let (draws, daemon) = apps();
        let others = [
            (Draws::default(), daemon, "a client without Draws.apps"),
            (draws, Features::default(), "a daemon without Features.scenes"),
        ];
        for (d, f, what) in others {
            let (mut w, asked) = scened(&[S, V]);
            assert_eq!(asked.len(), 2, "both windows wanted first: {asked:?}");
            assert!(w.scene_frame(S, 1, 1).is_some(), "S shows its scene frame 1");
            assert!(w.scene_frame(V, 1, 1).is_some(), "V shows its scene frame 1");

            w.attach([S, V]);
            w.scenes(d, f);
            let asked = w.asks();
            assert!(
                asked.len() == 2 && asked.contains(&Ask::Unwanted(S)) && asked.contains(&Ask::Unwanted(V)),
                "taken over by {what}: every scene window hears unwanted, once: {asked:?}"
            );
            assert_eq!(
                w.scene_frame(S, 2, 1),
                None,
                "taken over by {what}: a commit tagged before the program read unwanted is no scene frame for the daemon"
            );
            assert!(w.committed(V), "taken over by {what}: V's next commit is copied as pixels");
            let copy = begin_of(&mut w, V).expect("V goes as pixels");
            assert!(copy.whole, "the new client gets V whole");
        }
    }

    /// A scene frame's commit takes the window's next serial, the same count
    /// as the pixels' copies, and the daemon hears it with the program's seq;
    /// its frame callbacks go by the daemon's `Allow`.
    #[test]
    fn scene_commit_gets_next_serial() {
        assert_eq!(Windows::default().scene_frame(S, 1, 1), None, "no client: no daemon hears a scene frame");

        let (mut w, _) = scened(&[S]);
        let copy = begin_of(&mut w, S).expect("a pixel frame first");
        assert_eq!(copy.serial, 1);
        assert!(w.copied(S, 1, copy.mirror, Some(vec![])).is_some());
        w.read(S, 1);
        w.presented(S, 1);

        let mut first = None;
        let said = logs(|| first = w.scene_frame(S, 10, 1));
        assert_eq!(first, Some(ToDaemon::SceneCommit { id: S, serial: 2, seq: 10 }), "the scene frame 10 is the window's commit 2");
        assert!(
            about(&said, "DEBUG", S).iter().any(|l| numbers(l).contains(&2) && numbers(l).contains(&10)),
            "debug: SceneCommit with its window, serial and seq: {said}"
        );
        assert!(begin_of(&mut w, S).is_none(), "a scene frame is not copied");
        assert!(w.held(S), "no Allow yet: held until the client presents commit 2, as pixels are");
        assert!(w.presented(S, 2), "presented: the scene window draws again");

        w.allow(S, 4);
        assert_eq!(w.scene_frame(S, 11, 1), Some(ToDaemon::SceneCommit { id: S, serial: 3, seq: 11 }));
        assert!(!w.held(S), "3 < up_to 4: the scene window hears frame callbacks before 3 is presented");
        assert_eq!(w.scene_frame(S, 12, 1), Some(ToDaemon::SceneCommit { id: S, serial: 4, seq: 12 }));
        assert!(w.held(S), "4 = up_to: a further frame would go past the Allow");
        assert!(!w.presented(S, 4), "under Allow, Presented does not release the scene window: the daemon does");
        assert!(w.allow(S, 5), "Allow{{up_to: 5}} lets it draw again");

        assert_eq!(w.scene_frame(SurfaceId(99), 1, 1), None, "a window the client does not have: nothing for the daemon");

        // Back to pixels: the next copy takes the next serial.
        assert!(w.committed(S));
        let copy = begin_of(&mut w, S).expect("pixels again");
        assert_eq!(copy.serial, 5, "pixels after scene frames 2..=4: serial 5");
    }

    /// Pixels → scene → pixels → scene → pixels while frames are on their
    /// way (a copy on the copier, scene frames not presented): the mode
    /// changes on one commit whose serial is known, serials only grow, the
    /// first pixel frame after a scene is whole, and nothing stands.
    #[test]
    fn pixels_scene_pixels_with_frames_in_flight() {
        let (mut w, _) = scened(&[S]);
        w.allow(S, 100);
        let said = logs(|| {
            assert!(w.committed(S));
            let one = begin_of(&mut w, S).expect("pixels: copy 1");
            assert_eq!(one.serial, 1);

            // The first scene frame while copy 1 is still on the copier.
            assert_eq!(
                w.scene_frame(S, 1, 1),
                Some(ToDaemon::SceneCommit { id: S, serial: 2, seq: 1 }),
                "the switch to scene is commit 2: it does not wait for the pixels in flight"
            );
            // Copy 1 comes back late: if the daemon hears it, it is commit 1
            // (below the switch: dropped there), and its Read frees it.
            match w.copied(S, 1, one.mirror, Some(vec![Rect::new(0, 0, 4, 2)])) {
                Some(ToDaemon::Commit { serial, .. }) => {
                    assert_eq!(serial, 1, "the late copy keeps its own serial");
                    assert!(!w.read(S, 1), "a scene window is not copied again on a Read");
                }
                None => {}
                other => panic!("copy 1 back: {other:?}"),
            }
            assert_eq!(w.scene_frame(S, 2, 1), Some(ToDaemon::SceneCommit { id: S, serial: 3, seq: 2 }));

            // Back to pixels with scene frames 2 and 3 not presented.
            assert!(w.committed(S), "back to pixels: the window copies at once, copy 1 is long back");
            let four = begin_of(&mut w, S).expect("pixels again: a copy");
            assert_eq!(four.serial, 4, "the switch to pixels is commit 4");
            assert!(four.whole, "the first pixel frame after a scene is whole");

            // Scene again while copy 4 is on the copier.
            assert_eq!(w.scene_frame(S, 3, 1), Some(ToDaemon::SceneCommit { id: S, serial: 5, seq: 3 }), "the switch to scene is commit 5");
            match w.copied(S, 4, four.mirror, Some(vec![])) {
                Some(ToDaemon::Commit { serial, .. }) => {
                    assert_eq!(serial, 4);
                    w.read(S, 4);
                }
                None => {}
                other => panic!("copy 4 back: {other:?}"),
            }

            // And pixels again.
            assert!(w.committed(S), "pixels again: copy 4 is back, nothing holds the copy");
            let six = begin_of(&mut w, S).expect("pixels: a copy");
            assert_eq!(six.serial, 6, "the switch to pixels is commit 6");
            assert!(six.whole, "the first pixel frame after a scene is whole");
        });
        let info = about(&said, "INFO", S);
        assert_eq!(info.len(), 4, "info: one line per change of mode (to scene at 2, pixels at 4, scene at 5, pixels at 6): {said}");
        for (line, serial) in info.iter().zip([2u64, 4, 5, 6]) {
            assert!(numbers(line).contains(&serial), "the change of mode names its commit {serial}: {line}");
        }
    }

    // ---- T35b: late pixel copies, and commits of an older `wanted` ----

    /// A pixel copy that comes back after the window switched to its scene
    /// (its serial below the switch) does not reach the daemon after the
    /// scene frame, and frees the window at once: no `Read` ever comes for
    /// a commit the daemon never heard.
    #[test]
    fn a_late_copy_below_the_switch_is_not_sent() {
        let damage = || Some(vec![Rect::new(0, 0, 4, 2)]);

        // Back after the switch; pixels again later.
        let (mut w, _) = scened(&[S]);
        assert!(w.committed(S));
        let one = begin_of(&mut w, S).expect("pixels: copy 1");
        assert_eq!(w.scene_frame(S, 1, 1), Some(ToDaemon::SceneCommit { id: S, serial: 2, seq: 1 }), "the switch to scene is commit 2");
        let mut back = None;
        let said = logs(|| back = Some(w.copied(S, 1, one.mirror, damage())));
        assert_eq!(
            back,
            Some(None),
            "copy 1 came back after SceneCommit 2: the daemon must not hear Commit 1 after the scene frame (it would wait for its Read)"
        );
        assert!(
            about(&said, "DEBUG", S).iter().any(|l| numbers(l).contains(&1) && l.to_lowercase().contains("cop")),
            "debug: the late copy dropped, with its window and serial 1: {said}"
        );
        assert!(!w.read(S, 1), "the daemon never heard commit 1: nothing to read");
        assert!(w.committed(S), "the late copy holds the window no longer: back to pixels, it is copied at once, with no Read");
        let three = begin_of(&mut w, S).expect("pixels again: a copy");
        assert_eq!(three.serial, 3, "the switch back to pixels is commit 3");
        assert!(three.whole, "the first pixel frame after a scene is whole");
        assert!(
            matches!(w.copied(S, 3, three.mirror, damage()), Some(ToDaemon::Commit { serial: 3, .. })),
            "a copy above the switch goes to the daemon as before"
        );

        // Pixels again before the late copy is back: the commit that waited
        // is copied as soon as it is.
        let (mut w, _) = scened(&[S]);
        assert!(w.committed(S));
        let one = begin_of(&mut w, S).expect("pixels: copy 1");
        assert!(w.scene_frame(S, 1, 1).is_some(), "the switch to scene is commit 2");
        assert!(!w.committed(S), "copy 1 is still on the copier: the pixel commit waits");
        assert_eq!(w.copied(S, 1, one.mirror, damage()), None, "copy 1 below the switch: no Commit for the daemon");
        let three = begin_of(&mut w, S).expect("the pixel commit that waited is copied now: no Read comes for a copy the daemon never heard");
        assert_eq!(three.serial, 3);
        assert!(three.whole, "the first pixel frame after a scene is whole");
    }

    /// `frame(seq, epoch)`: the frame went on the socket of the program's
    /// `epoch`-th `wanted` (1 for the first). A commit of an older `wanted`
    /// (the session taken over, or the window hidden and shown in one
    /// `tell()`, while it was on its way) is no scene frame for the daemon:
    /// its frame never comes on the new socket. It takes no serial and holds
    /// nothing: the program hears its frame callback and sends the next
    /// frame on the new socket.
    #[test]
    fn a_commit_of_an_older_wanted_is_no_scene_frame() {
        let (draws, daemon) = apps();

        // Taken over between frame and commit.
        let (mut w, asked) = scened(&[S]);
        assert_eq!(asked, [Ask::Wanted(S)], "wanted 1");
        assert_eq!(w.scene_frame(S, 1, 1), Some(ToDaemon::SceneCommit { id: S, serial: 1, seq: 1 }), "a frame of wanted 1 while wanted 1 holds");
        assert!(w.presented(S, 1));
        w.attach([S]);
        w.scenes(draws, daemon);
        assert_eq!(w.asks(), [Ask::Unwanted(S), Ask::Wanted(S)], "taken over by a client that draws programs: unwanted, then wanted 2");
        let mut stale = Some(ToDaemon::Gone { id: S });
        let said = logs(|| stale = w.scene_frame(S, 2, 1));
        assert_eq!(stale, None, "frame 2 went on the socket of wanted 1, which is closed: no SceneCommit, the daemon would wait for it on the new socket");
        assert!(
            about(&said, "DEBUG", S).iter().any(|l| numbers(l).contains(&1) && numbers(l).contains(&2)),
            "debug: the commit of an older wanted, with the window, its epoch 1 and the current 2: {said}"
        );
        assert!(!w.held(S), "the program waits for this commit's frame callback: a frame nobody will show must not hold the window");
        assert_eq!(
            w.scene_frame(S, 3, 2),
            Some(ToDaemon::SceneCommit { id: S, serial: 1, seq: 3 }),
            "the next frame, on the new socket, is the new client's commit 1: the stale commit took no serial"
        );

        // Hidden and shown in one tell(): the program reads unwanted and
        // wanted after it committed.
        let (mut w, _) = scened(&[S]);
        assert!(w.scene_frame(S, 1, 1).is_some());
        assert!(w.presented(S, 1));
        w.visible(S, false);
        w.visible(S, true);
        assert_eq!(w.asks(), [Ask::Unwanted(S), Ask::Wanted(S)], "hidden and shown: unwanted, then wanted 2");
        assert_eq!(w.scene_frame(S, 2, 1), None, "a frame of wanted 1 after wanted 2: no SceneCommit");
        assert!(!w.held(S), "commit 1 is presented and the stale one took no serial: the window draws on");
        assert_eq!(w.scene_frame(S, 3, 2), Some(ToDaemon::SceneCommit { id: S, serial: 2, seq: 3 }), "a frame of wanted 2: the window's next serial");

        // Each wanted is one more, also across clients.
        w.visible(S, false);
        w.visible(S, true);
        w.detach();
        w.attach([S]);
        w.scenes(draws, daemon);
        assert_eq!(w.asks().iter().filter(|a| **a == Ask::Wanted(S)).count(), 2, "wanted 3 and 4");
        for old in [1, 2, 3] {
            assert_eq!(w.scene_frame(S, 4, old), None, "a frame of wanted {old} while wanted 4 holds: no SceneCommit");
        }
        assert_eq!(w.scene_frame(S, 5, 4), Some(ToDaemon::SceneCommit { id: S, serial: 1, seq: 5 }), "a frame of wanted 4");
    }

    // ---- T53b: nothing of the windows goes while the session is locked ----
    //
    // A modified client could show what the honest one hides behind the
    // lock: while the session is locked, no copy of a window's pixels and
    // no program's scene leaves the server. Unlocked, every window goes
    // again whole: its first frame owes nothing to what the client had
    // before the lock. The lock's own scene (`Part::Lock`) is the shell's
    // and does not pass here.

    /// No window to copy.
    const NO_IDS: [SurfaceId; 0] = [];

    /// `id`'s pending commit copied, sent, read and presented.
    fn sent(w: &mut Windows, id: SurfaceId) {
        let copy = begin_of(w, id).expect("a copy before the lock");
        assert!(w.copied(id, copy.serial, copy.mirror, Some(vec![])).is_some(), "unlocked, a copy goes to the daemon");
        w.read(id, copy.serial);
        w.presented(id, copy.serial);
    }

    /// A client attached with `ids`, each shown to it once: the client has
    /// their pixels from before the lock.
    fn shown(ids: &[SurfaceId]) -> Windows {
        let mut w = Windows::default();
        w.attach(ids.iter().copied());
        for &id in ids {
            sent(&mut w, id);
        }
        w
    }

    /// Whether `said` has an INFO line about the lock.
    fn tells_lock(said: &str) -> bool {
        said.lines().any(|l| l.contains("INFO") && l.to_lowercase().contains("lock"))
    }

    #[test]
    fn t53b_while_locked_no_window_is_copied() {
        let mut w = shown(&[W]);
        let mut start = vec![SurfaceId(0)];
        let said = logs(|| start = w.lock(true));
        assert_eq!(start, NO_IDS, "locking copies nothing");
        assert!(tells_lock(&said), "info: the windows stop going while the session is locked: {said}");

        assert!(!w.committed(W), "locked: a commit of W starts no copy");
        let (copy, out) = begin(&mut w);
        assert!(copy.is_none(), "locked: no copy of W's pixels is made");
        assert!(out.is_empty(), "locked: the daemon hears nothing of W: {:?}", out.iter().map(|(m, _)| m).collect::<Vec<_>>());
        let mut out = Vec::new();
        let bigger = Shape { width: 8, ..SHAPE };
        assert!(w.begin(W, bigger, CommitCounter::default(), &mut out).unwrap().is_none(), "locked: a new size is no copy either");
        assert!(out.is_empty(), "locked: a new size is no Surface for the daemon");
        assert!(!w.resend(W), "locked: the client asking for W again gets nothing");
        assert!(begin(&mut w).0.is_none(), "locked: no copy after a Resend");

        assert!(!w.visible(W, false).1);
        assert!(!w.visible(W, true).1, "locked: the client showing W again starts no copy");
        assert!(begin(&mut w).0.is_none(), "locked: no copy after Visible");

        // A window opened behind the lock.
        let new = SurfaceId(8);
        assert!(!w.committed(new), "locked: a window opened behind the lock starts no copy");
        assert!(w.begin(new, SHAPE, CommitCounter::default(), &mut out).unwrap().is_none(), "locked: no copy of a new window");
        assert!(out.is_empty(), "locked: the daemon hears nothing of a new window");
    }

    /// A copy made before the lock and back from the copier after it: what
    /// goes while the session is locked is nothing, the copy too. The daemon
    /// never hears it, so no `Read` comes: the window is not held for it.
    #[test]
    fn t53b_a_copy_back_after_locking_is_not_sent() {
        let mut w = shown(&[S]);
        w.allow(S, 3);
        assert!(w.committed(S));
        let two = begin_of(&mut w, S).expect("copy 2, made before the lock");
        assert_eq!(two.serial, 2);
        w.lock(true);
        let mut back = None;
        let said = logs(|| back = Some(w.copied(S, 2, two.mirror, Some(vec![Rect::new(0, 0, 4, 2)]))));
        assert_eq!(back, Some(None), "copy 2 came back while the session is locked: no Commit for the daemon");
        assert!(
            about(&said, "DEBUG", S).iter().any(|l| numbers(l).contains(&2)),
            "debug: the copy not sent for the lock, with its window and serial 2: {said}"
        );
        assert!(!w.read(S, 2), "the daemon never heard commit 2: nothing to read");
        assert!(!w.committed(S), "still locked: no copy");

        // Unlocked: the copy that was not sent holds nothing, S goes whole.
        assert_eq!(w.lock(false), [S], "unlocked: S is copied at once, the unsent copy holds it no longer");
        let copy = begin_of(&mut w, S).expect("S again after the lock");
        assert!(copy.whole, "the first copy after the lock is whole");
        assert!(copy.serial > 2, "serials only grow: {}", copy.serial);
    }

    #[test]
    fn t53b_while_locked_programs_send_no_scenes() {
        let (draws, daemon) = apps();
        let (mut w, asked) = scened(&[S]);
        assert_eq!(asked, [Ask::Wanted(S)], "wanted 1");
        assert!(w.scene_frame(S, 1, 1).is_some(), "unlocked, a scene frame goes");
        assert!(w.presented(S, 1));

        w.lock(true);
        assert_eq!(w.asks(), [Ask::Unwanted(S)], "locked: the program hears unwanted and sends its scene no more");
        assert_eq!(w.scene_frame(S, 2, 1), None, "locked: a scene frame on its way is no SceneCommit for the daemon");

        // Nothing wants a scene while the session is locked.
        assert_eq!(w.lock(true), NO_IDS);
        w.visible(S, false);
        w.visible(S, true);
        w.scenes(draws, daemon);
        assert!(!w.committed(V));
        w.scene_made(V);
        assert_eq!(w.asks(), NONE, "locked: locking again, showing the window, the client's draws or a new scene object want no scene");
        assert_eq!(w.scene_frame(V, 1, 1), None, "locked: no scene frame of a window opened behind the lock");

        // Unlocked: wanted again, on a new socket; a frame of the old one is no frame.
        w.lock(false);
        let asked = w.asks();
        assert!(asked.contains(&Ask::Wanted(S)), "unlocked: S's program is wanted again: {asked:?}");
        assert!(asked.contains(&Ask::Wanted(V)), "unlocked: V's program, made behind the lock, is wanted: {asked:?}");
        assert!(!asked.iter().any(|a| matches!(a, Ask::Unwanted(_))), "unlocked: nobody hears unwanted: {asked:?}");
        assert_eq!(w.scene_frame(S, 3, 1), None, "a frame of the wanted before the lock is no SceneCommit");
        assert!(matches!(w.scene_frame(S, 4, 2), Some(ToDaemon::SceneCommit { id: S, seq: 4, .. })), "a frame of the wanted after the lock goes");
    }

    #[test]
    fn t53b_unlocking_sends_every_shown_window_whole() {
        let (moved, new, hidden) = (SurfaceId(10), SurfaceId(8), SurfaceId(9));
        let mut w = shown(&[W, moved, hidden]);
        let mut start = Vec::new();
        let said = logs(|| {
            w.lock(true);
            // Behind the lock: one window draws, one is opened, one hidden.
            w.committed(moved);
            w.committed(new);
            w.visible(hidden, false);
            start = w.lock(false);
        });
        assert!(tells_lock(&said), "info: the windows go again once the session is unlocked: {said}");
        start.sort();
        assert_eq!(start, [W, new, moved], "unlocked: every shown window is copied now, also the ones that did not draw behind the lock");
        for id in [W, new, moved] {
            assert_eq!(w.since(id), None, "unlocked: {id:?}'s damage is the whole buffer, not since its copy before the lock");
            let mut out = Vec::new();
            let copy = w.begin(id, SHAPE, CommitCounter::default(), &mut out).unwrap().expect("a copy after the lock");
            assert!(copy.whole, "unlocked: {id:?}'s first copy is whole");
            assert!(
                matches!(out.as_slice(), [(ToDaemon::Surface { id: s, .. }, Some(_))] if *s == id),
                "unlocked: the daemon hears {id:?} anew, with new memory: {:?}",
                out.iter().map(|(m, _)| m).collect::<Vec<_>>()
            );
            assert!(matches!(w.copied(id, copy.serial, copy.mirror, Some(vec![])), Some(ToDaemon::Commit { .. })), "unlocked: copies go as before");
        }

        // Hidden at the unlock: whole once the client shows it.
        assert!(w.visible(hidden, true).1, "the window hidden at the unlock is copied once shown");
        let copy = begin_of(&mut w, hidden).expect("the hidden window, shown");
        assert!(copy.whole, "its first copy after the lock is whole");

        // Unlocked twice: nothing more.
        assert_eq!(w.lock(false), NO_IDS, "unlocked again: nothing is sent again");
    }

    /// Unlocked all along (the adapter tells every draw): nothing changes.
    #[test]
    fn t53b_never_locked_changes_nothing() {
        let mut w = shown(&[W]);
        assert_eq!(w.lock(false), NO_IDS, "never locked: nothing to send again");
        assert_eq!(w.asks(), NONE);
        assert!(w.committed(W), "unlocked: copies as before");
        let (copy, out) = begin(&mut w);
        assert!(!copy.expect("a copy").whole && out.is_empty(), "unlocked: the same memory, only the damage");
    }

    /// The lock is the session's, not the client's: a client that attaches
    /// behind it gets no window until the session is unlocked.
    #[test]
    fn t53b_a_client_attached_behind_the_lock_gets_nothing() {
        let mut w = shown(&[W]);
        w.lock(true);
        w.detach();
        let start = w.attach([W]);
        for id in start {
            let mut out = Vec::new();
            assert!(w.begin(id, SHAPE, CommitCounter::default(), &mut out).unwrap().is_none(), "locked: a new client gets no copy of {id:?}");
            assert!(out.is_empty(), "locked: the daemon hears nothing of {id:?}");
        }
        assert!(!w.committed(W), "locked: no copy after the attach");
        assert_eq!(w.lock(false), [W], "unlocked: the new client gets W");
        assert!(begin(&mut w).0.expect("W after the lock").whole);
    }
}
