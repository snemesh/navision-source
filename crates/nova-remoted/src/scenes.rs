// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Programs' scenes on their way to the client (T44): a window whose
//! program draws a scene (`ToDaemon::Scene`, its socket read by the hub)
//! goes to a client with `Draws.apps` as `surface::ToClient::Scene`
//! (`AppFrame`) on the window's stream, not as pixels.
//!
//! What it keeps per window: the program's socket as [`crate::apps::Apps`]
//! checks it, the checked frames and the compositor's `SceneCommit`s until
//! they meet by `seq` (the frame goes out with the compositor's `serial`),
//! its own copy of the checked list (a whole frame for the first frame of
//! the scene mode, for `Resend` and after a frame the client never got),
//! the generation (`epoch`) it counts for the client, and the pace of the
//! window's scene lane ([`crate::pace`], `Allow{id, up_to}` at most at
//! 60 Hz). Pure: no sockets and no clock of its own — the hub passes what
//! it heard and `now`, and does what [`Do`] says.

use crate::{
    apps::{self, Apps, Checked, Heard, MAX_ELEMENTS},
    blobs::Blobs,
    pace::{Lane, Pace, Path},
};
use nova_remote_protocol::surface::Hint;
use nova_remote_feed::{
    app::{ToApp, ToDaemon},
    ToCompositor,
};
use nova_remote_protocol::{
    scene::{local::HintKinds, Delta, Lenient, Piece},
    surface::{self, AppBody, AppFrame, SurfaceId, BATCH_BYTES},
    wire, Input, PointerMotion,
};
use std::{
    collections::{BTreeMap, HashMap},
    os::fd::OwnedFd,
    time::{Duration, Instant},
};

/// A scene window's stream: over sound (15), under the model (20).
pub const SCENE_PRIORITY: i32 = 18;

/// A big whole frame's priority: the pixels' (`Channel::Surface`), so that
/// it does not hold the other windows' scenes while it goes.
pub const WHOLE_PRIORITY: i32 = 10;

/// A whole frame over this many bytes goes at [`WHOLE_PRIORITY`]. Why: a
/// first frame or a `Resend` of a long list takes several frames of the
/// Mac to cross a slow link, and the deltas of the other scene windows
/// must not wait behind it; a small one (a dialog, a short list) goes at
/// once. What it cuts: a whole frame of a few rows is not slowed down.
const WHOLE_LOW_BYTES: usize = 16 << 10;

/// Frames of a window's program that wait for their `SceneCommit`. Why:
/// the program draws only when the compositor lets it (frame callbacks,
/// `Allow`), a few frames ahead of the commits at most; past this the
/// oldest is taken as one whose commit never comes. What it cuts: a
/// program that sends frames without committing them holds no more.
const MAX_WAITING: usize = 128;

/// The bytes of a window's frames that wait for their `SceneCommit`. Why:
/// each one holds a change of up to `wire::MAX_FRAME` (16 MiB), so
/// [`MAX_WAITING`] of them would be gigabytes; as much as a program's
/// whole list may be (`apps::MAX_LIST_BYTES`) holds the few frames a
/// program draws ahead. Past it the oldest is taken as one whose commit
/// never comes. What it cuts: a program that sends big frames without
/// committing them holds 32 MiB, not 2 GiB.
const MAX_WAITING_BYTES: usize = 32 << 20;

/// Room left in a part of a frame for what goes around its pieces.
const PART_ROOM: usize = 4 << 10;

/// Frames sent to the client whose program's number a window keeps, by
/// their serial (T55). Why: a `ScrollAt` names the frame the client
/// scrolled from, a few frames behind the last one sent at most (its RTT
/// at 120 Hz is far below this). What it cuts: a `ScrollAt` from an older
/// frame says `frame: 0` to the program, not known.
const MAX_SENT: usize = 256;

/// How long a click waits for the program to draw the client's scroll
/// (T55). Why: the click must land on the row the Mac showed under it,
/// which the program shows only after its `Scrolled`; a program at 60 Hz
/// draws it within a frame or two. What it cuts: a program that never
/// says the scroll's serial in its hints delays a click by this, once.
const HOLD: Duration = Duration::from_millis(100);

/// What the hub does after something a scene window's program, the
/// compositor or the client said.
#[derive(Clone, Debug)]
pub enum Do {
    /// Write `msg` on window `id`'s stream to the client, the stream's
    /// priority set to `priority` before it is written: 18 for a scene
    /// window (over sound, under the model), 10 for a whole frame of more
    /// than about 16 KB.
    Client { id: SurfaceId, msg: surface::ToClient, priority: i32 },
    /// Tell the compositor (`Allow` of a scene window).
    Compositor(ToCompositor),
    /// Tell window `id`'s program (`Welcome`, `Gone`).
    App(SurfaceId, ToApp),
}

/// The scene windows of the attached client.
pub struct Scenes {
    apps: Apps,
    hints: HintKinds,
    refresh_mhz: u32,
    pace: Pace,
    windows: HashMap<SurfaceId, Window>,
    /// What the client was told of each window, over its scenes: a window
    /// named a scene again is the same window to the client.
    told: HashMap<SurfaceId, Told>,
    /// Each window's size in points and its scale (`ToDaemon::Surface`),
    /// for a program that does not say them in its frames.
    sizes: HashMap<SurfaceId, ((f32, f32), f64)>,
    /// The client's scrolls not yet in a frame of their program: the
    /// newest serial of each window's list (T55).
    scrolls: HashMap<(SurfaceId, String), u32>,
    /// Input held behind them (a click, what came after it), in order,
    /// a run of pointer motions as its last (T55b); when the first click
    /// was held.
    held: Vec<ToCompositor>,
    held_since: Option<Instant>,
}

/// What the client has of a window, over its scenes.
#[derive(Default)]
struct Told {
    /// The generation of its last whole frame.
    epoch: u64,
    /// It was sent hints: a whole frame without any says none.
    hinted: bool,
}

/// One scene of a window.
#[derive(Default)]
struct Window {
    /// The scene is over (`Gone` said): what the program says goes nowhere.
    gone: bool,
    /// Checked frames that wait for their commit, by the program's number,
    /// with the bytes each came in and when it came, and the sum of those.
    waiting: BTreeMap<u32, (Checked, usize, Instant)>,
    waiting_bytes: usize,
    /// Commits that wait for their frame: the program's number, the serial.
    commits: BTreeMap<u32, u64>,
    /// The number of the last frame heard.
    heard: u32,
    /// The number of the last frame in `list`.
    applied: u32,
    /// The daemon's copy: the program's list after frame `applied`, as the
    /// client gets it, with the hints that lie on it.
    list: Vec<Lenient<Piece>>,
    hints: Option<Vec<Lenient<Hint>>>,
    /// When the frame of `hints` came: a motion among them sent again
    /// later is that much further in (audit 7).
    hints_came: Option<Instant>,
    /// The window in points and its scale as the program said them with
    /// the frames in `list` (T44c): over the compositor's `Surface`, which
    /// says the buffer's pixels and comes not at all while a scene.
    size: Option<(f32, f32)>,
    scale: Option<f64>,
    /// Settings' motion switch the program said last (T38c); `None`
    /// before it said one: things move.
    motion: Option<bool>,
    /// The client has `list` as it is: the next frame may be a delta.
    synced: bool,
    /// The window went as pixels from this commit: a scene frame below it
    /// is dropped.
    pixels: u64,
    /// The serial of the last frame the client was sent of this scene.
    sent: Option<u64>,
    /// The program's number of the frames sent, by their serial (at most
    /// [`MAX_SENT`]): a `ScrollAt` says the serial, `Scrolled` the number.
    frames: BTreeMap<u64, u32>,
    /// A commit came: the window's pace counts.
    committed: bool,
    /// The last `up_to` told the compositor, and when to ask the pace again.
    allowed: u64,
    again: Option<Instant>,
}

impl Scenes {
    /// For a client whose fastest screen refreshes at `refresh_mhz` and
    /// which moves the hints of `hints` itself (`Draws.hints`).
    pub fn new(refresh_mhz: u32, hints: HintKinds) -> Self {
        Self {
            apps: Apps::default(),
            hints,
            refresh_mhz,
            pace: Pace::new(refresh_mhz),
            windows: HashMap::new(),
            told: HashMap::new(),
            sizes: HashMap::new(),
            scrolls: HashMap::new(),
            held: Vec::new(),
            held_since: None,
        }
    }

    /// The path as quinn sees it now: frames a scene window may have in flight.
    pub fn path(&mut self, path: Path) {
        self.pace.path(path);
    }

    /// The client's fastest screen refreshes at `refresh_mhz` now.
    pub fn refresh(&mut self, refresh_mhz: u32) {
        self.refresh_mhz = refresh_mhz;
        self.pace.refresh(refresh_mhz);
    }

    /// The compositor described window `id` (`ToDaemon::Surface`): its
    /// frames go with this size.
    pub fn size(&mut self, id: SurfaceId, width: u32, height: u32, scale: f64) {
        let points = |px: u32| (f64::from(px) / scale.max(f64::MIN_POSITIVE)) as f32;
        self.sizes.insert(id, ((points(width), points(height)), scale));
    }

    /// The compositor named window `id` a scene (`ToDaemon::Scene`, its
    /// socket kept by the hub): its program has not said `Hello` yet. A
    /// window named again starts a new scene: its first frame goes whole.
    pub fn open(&mut self, id: SurfaceId, now: Instant) -> Vec<Do> {
        let _ = now;
        self.apps.open(id, self.hints);
        if self.windows.insert(id, Window::default()).is_some() {
            self.pace.forget(Lane::Scene(id));
        }
        Vec::new()
    }

    /// One message of window `id`'s program as it came on its socket (the
    /// CBOR of a `nova_remote_feed::app::ToDaemon`), `fd` the descriptor
    /// that came with it. Counted before it is read: the CBOR items of a
    /// frame's `Delta.middle` (`apps::elements`), apart from its hints,
    /// which are a list of numbers on this socket and are counted on their
    /// own when read (`apps`).
    pub fn heard(&mut self, id: SurfaceId, bytes: &[u8], fd: Option<OwnedFd>, blobs: &mut Blobs, now: Instant) -> Vec<Do> {
        let Some(window) = self.windows.get(&id) else {
            tracing::warn!(window = id.0, len = bytes.len(), "remote: a program's message for a window that is not a scene; dropped");
            return Vec::new();
        };
        if window.gone {
            tracing::debug!(window = id.0, len = bytes.len(), "remote: a program's message after its scene ended; dropped");
            return Vec::new();
        }
        match middle(bytes) {
            Some(n) if n <= MAX_ELEMENTS => {}
            counted => {
                let why = match counted {
                    Some(n) => format!("a frame whose middle is {n} CBOR items at every level, at most {MAX_ELEMENTS}"),
                    None => format!("a message whose CBOR items cannot be counted from their heads (at most {MAX_ELEMENTS})"),
                };
                tracing::warn!(window = id.0, len = bytes.len(), why = %why, "remote: a program's scene refused unread; the window goes as pixels");
                return self.end(id, blobs);
            }
        }
        let msg = match wire::decode::<ToDaemon>(bytes) {
            Ok(msg) => msg,
            Err(err) => {
                tracing::warn!(window = id.0, len = bytes.len(), %err, "remote: a program's message that does not read; skipped");
                return Vec::new();
            }
        };
        match self.apps.heard(id, msg, fd, blobs) {
            Heard::Nothing => Vec::new(),
            Heard::Say(msg) => vec![Do::App(id, msg)],
            Heard::Gone => {
                self.forget(id);
                let mut out = vec![Do::App(id, ToApp::Gone)];
                out.extend(self.settle());
                out
            }
            Heard::Frame(checked) => {
                let Some(window) = self.windows.get_mut(&id) else { return Vec::new() };
                // Each frame changes the list the one before left: the
                // copy takes them in the order they came, which their
                // numbers must follow.
                if checked.seq <= window.heard {
                    let why = "remote: a program's frame numbered out of its order; the window goes as pixels";
                    tracing::warn!(window = id.0, seq = checked.seq, after = window.heard, "{why}");
                    return self.end(id, blobs);
                }
                window.heard = checked.seq;
                window.waiting_bytes += bytes.len();
                window.waiting.insert(checked.seq, (checked, bytes.len(), now));
                while window.waiting.len() > MAX_WAITING {
                    if let Some((seq, frame, came)) = window.take_first() {
                        tracing::debug!(window = id.0, seq, "remote: a scene frame waited too long for its commit; taken as dropped");
                        window.apply(id, frame, came);
                        window.synced = false;
                    }
                }
                while window.waiting_bytes > MAX_WAITING_BYTES {
                    let waited = window.waiting_bytes;
                    let Some((seq, frame, came)) = window.take_first() else { break };
                    tracing::warn!(
                        window = id.0,
                        seq,
                        waited,
                        "remote: a program's scene frames wait for their commits over {MAX_WAITING_BYTES} bytes; the oldest taken as dropped"
                    );
                    window.apply(id, frame, came);
                    window.synced = false;
                }
                let mut out = self.resolve(id, now);
                out.extend(self.settle());
                out
            }
        }
    }

    /// The compositor's `SceneCommit{id, serial, seq}`: the program's
    /// frame `seq` is the window's commit `serial`.
    pub fn commit(&mut self, id: SurfaceId, serial: u64, seq: u32, now: Instant) -> Vec<Do> {
        let Some(window) = self.windows.get_mut(&id).filter(|w| !w.gone) else {
            tracing::debug!(window = id.0, serial, seq, "remote: a scene commit of a window that is no scene");
            return Vec::new();
        };
        window.committed = true;
        self.pace.committed(Lane::Scene(id), serial, now);
        if seq <= window.applied {
            tracing::debug!(window = id.0, serial, seq, "remote: a scene commit of a frame already passed; skipped");
            self.pace.skipped(Lane::Scene(id), serial, now);
        } else {
            window.commits.insert(seq, serial);
        }
        let mut out = self.resolve(id, now);
        out.extend(self.allow(id, now));
        out.extend(self.settle());
        out
    }

    /// The compositor's pixel `Commit{id, serial}`: window `id` goes as
    /// pixels from `serial` on; a scene frame below it is dropped, and the
    /// next scene frame goes whole. Nothing for a window that is no scene.
    /// (The compositor copies the first pixel commit after a scene whole,
    /// and the client keeps the window's pixels under its scene (T37c);
    /// `surfaces.rs` is T50's in this wave.)
    pub fn pixels(&mut self, id: SurfaceId, serial: u64, now: Instant) -> Vec<Do> {
        let _ = now;
        if let Some(window) = self.windows.get_mut(&id).filter(|w| !w.gone) {
            window.pixels = window.pixels.max(serial);
            window.synced = false;
        }
        Vec::new()
    }

    /// What the client said of a window (`Presented`, `Resend`); nothing
    /// for a window that is no scene.
    pub fn client(&mut self, msg: &surface::ToServer, now: Instant) -> Vec<Do> {
        match *msg {
            surface::ToServer::Presented { id, serial } if self.is_scene(id) => {
                self.pace.presented(Lane::Scene(id), serial, now);
                self.allow(id, now).into_iter().collect()
            }
            surface::ToServer::Resend { id } if self.is_scene(id) => {
                let Some(window) = self.windows.get_mut(&id) else { return Vec::new() };
                let Some(serial) = window.sent else { return Vec::new() };
                window.synced = false;
                let (frames, _) = self.send(id, serial, None, now);
                frames
            }
            _ => Vec::new(),
        }
    }

    /// What the client put in (`Input`), as the hub hears it (T55). A
    /// `ScrollAt` becomes the window's program's `Scrolled`, its `frame`
    /// the program's number of the frame the client scrolled from (0 when
    /// not known). A button waits while a `ScrollAt` is not yet in a frame
    /// of its program (the `serial` of its list's `Scroll` hint), what
    /// comes after it waits with it, [`HOLD`] at most; the rest goes to
    /// the compositor at once.
    pub fn input(&mut self, input: Input, now: Instant) -> Vec<Do> {
        let to = |input| Do::Compositor(ToCompositor::Input(input));
        match input {
            Input::ScrollAt { surface: id, key, offset, serial, frame } => {
                let Some(window) = self.windows.get(&id).filter(|w| !w.gone) else {
                    tracing::warn!(window = id.0, %key, serial, "remote: a client's scroll of a window that is no scene; dropped");
                    return Vec::new();
                };
                let frame = window.frames.get(&frame).copied().unwrap_or(0);
                if !window.drew(&key, serial) {
                    let newest = self.scrolls.entry((id, key.clone())).or_default();
                    *newest = (*newest).max(serial);
                }
                vec![Do::App(id, ToApp::Scrolled { key, offset, serial, frame })]
            }
            Input::ReleaseAll => {
                let mut out = self.release();
                out.push(to(Input::ReleaseAll));
                out
            }
            input @ Input::Button { .. } if !self.scrolls.is_empty() || !self.held.is_empty() => {
                self.held_since.get_or_insert(now);
                self.held.push(ToCompositor::Input(input));
                Vec::new()
            }
            input if !self.held.is_empty() => {
                self.held.push(ToCompositor::Input(input));
                Vec::new()
            }
            input => vec![to(input)],
        }
    }

    /// A pointer motion of the client: it waits with a held click in its
    /// place among the buttons (the last of motions in a row), else goes
    /// at once.
    pub fn pointer(&mut self, motion: PointerMotion) -> Vec<Do> {
        match self.held.last_mut() {
            None => return vec![Do::Compositor(ToCompositor::Pointer(motion))],
            Some(ToCompositor::Pointer(last)) => *last = motion,
            Some(_) => self.held.push(ToCompositor::Pointer(motion)),
        }
        Vec::new()
    }

    /// Time passed: the `Allow`s a scene window's beat lets out now, and
    /// a click held over [`HOLD`].
    pub fn tick(&mut self, now: Instant) -> Vec<Do> {
        let due: Vec<SurfaceId> = self.windows.iter().filter(|(_, w)| w.again.is_some_and(|at| at <= now)).map(|(id, _)| *id).collect();
        let mut out: Vec<Do> = due.into_iter().filter_map(|id| self.allow(id, now)).collect();
        if self.held_since.is_some_and(|at| at + HOLD <= now) {
            for ((id, key), serial) in self.scrolls.drain() {
                tracing::warn!(window = id.0, %key, serial, "remote: a client's scroll not in a frame of its program after {HOLD:?}; the click goes as it is");
            }
            out.extend(self.release());
        }
        out
    }

    /// When to call [`Scenes::tick`] with no other event.
    pub fn wake(&self) -> Option<Instant> {
        self.windows.values().filter_map(|w| w.again).chain(self.held_since.map(|at| at + HOLD)).min()
    }

    /// Window `id`'s scene is over (its socket closed, the window is gone):
    /// its bitmaps are no longer pinned.
    pub fn close(&mut self, id: SurfaceId, blobs: &mut Blobs) -> Vec<Do> {
        self.apps.close(id, blobs);
        self.windows.remove(&id);
        self.pace.forget(Lane::Scene(id));
        self.scrolls.retain(|(window, _), _| *window != id);
        self.settle()
    }

    /// A new connection to the compositor: every scene's state is wiped,
    /// its pins let go.
    pub fn clear(&mut self, blobs: &mut Blobs) {
        for id in self.windows.keys() {
            self.apps.close(*id, blobs);
        }
        if !self.held.is_empty() {
            tracing::debug!(held = self.held.len(), "remote: input held behind a scroll dropped with the scenes");
        }
        *self = Self::new(self.refresh_mhz, self.hints);
    }

    fn is_scene(&self, id: SurfaceId) -> bool {
        self.windows.get(&id).is_some_and(|w| !w.gone)
    }

    /// The scene ends here: `Gone` to its program, its pins let go.
    fn end(&mut self, id: SurfaceId, blobs: &mut Blobs) -> Vec<Do> {
        self.apps.close(id, blobs);
        self.forget(id);
        let mut out = vec![Do::App(id, ToApp::Gone)];
        out.extend(self.settle());
        out
    }

    /// The scene is over: what is left of it waits for nothing.
    fn forget(&mut self, id: SurfaceId) {
        if let Some(window) = self.windows.get_mut(&id) {
            *window = Window { gone: true, ..Window::default() };
        }
        self.pace.forget(Lane::Scene(id));
        self.scrolls.retain(|(window, _), _| *window != id);
    }

    /// The scrolls the programs drew are met; with none left, the held
    /// input goes.
    fn settle(&mut self) -> Vec<Do> {
        let windows = &self.windows;
        self.scrolls.retain(|(id, key), serial| !windows.get(id).is_some_and(|w| w.drew(key, *serial)));
        if self.scrolls.is_empty() {
            self.release()
        } else {
            Vec::new()
        }
    }

    /// The held input to the compositor, in its order.
    fn release(&mut self) -> Vec<Do> {
        self.held_since = None;
        self.held.drain(..).map(Do::Compositor).collect()
    }

    /// The frames that met their commits go to the client, in order; a
    /// frame whose commit never comes (a later one came) goes into the
    /// daemon's copy only.
    fn resolve(&mut self, id: SurfaceId, now: Instant) -> Vec<Do> {
        let mut out = Vec::new();
        while let Some(window) = self.windows.get_mut(&id) {
            let Some(&seq) = window.waiting.keys().next() else { break };
            let serial = window.commits.remove(&seq);
            if serial.is_none() && window.commits.range(seq + 1..).next().is_none() {
                break;
            }
            let Some((_, frame, came)) = window.take_first() else { break };
            let hints = window.apply(id, frame, came);
            let Some(serial) = serial else {
                tracing::debug!(window = id.0, seq, "remote: a scene frame whose commit never came; the next goes whole");
                window.synced = false;
                continue;
            };
            if serial < window.pixels {
                tracing::debug!(window = id.0, seq, serial, pixels = window.pixels, "remote: a scene frame below the window's pixels; dropped");
                window.synced = false;
                self.pace.skipped(Lane::Scene(id), serial, now);
                continue;
            }
            let (frames, bytes) = self.send(id, serial, hints, now);
            out.extend(frames);
            self.pace.sent(Lane::Scene(id), serial, bytes as u64, now);
        }
        // Commits of frames that went into the copy unsent.
        if let Some(window) = self.windows.get_mut(&id) {
            let applied = window.applied;
            let passed: Vec<u32> = window.commits.range(..=applied).map(|(seq, _)| *seq).collect();
            for seq in passed {
                if let Some(serial) = window.commits.remove(&seq) {
                    self.pace.skipped(Lane::Scene(id), serial, now);
                }
            }
        }
        out
    }

    /// The copy of window `id` as commit `serial` to the client: a delta
    /// (`list` just changed by the frame whose own body and `hints` it
    /// carries) while the client is in step, else the whole copy of a
    /// newer generation, its motions `now` as far in as they went since
    /// their frame came ([`aged`]). In parts when it is big; its bytes on
    /// the wire, after zstd ([`packed`]).
    fn send(&mut self, id: SurfaceId, serial: u64, hints: Option<(AppBody, Option<Vec<Lenient<Hint>>>)>, now: Instant) -> (Vec<Do>, usize) {
        let Some(window) = self.windows.get_mut(&id) else { return (Vec::new(), 0) };
        let told = self.told.entry(id).or_default();
        let (body, hints) = match hints.filter(|_| window.synced) {
            Some((delta, hints)) => (delta, hints),
            None => {
                told.epoch += 1;
                let since = window.hints_came.map_or(Duration::ZERO, |came| now.saturating_duration_since(came));
                let hints = window.hints.clone().map(|h| aged(h, since)).or_else(|| told.hinted.then(Vec::new));
                (AppBody::Whole(window.list.clone()), hints)
            }
        };
        told.hinted |= hints.is_some();
        window.synced = true;
        window.sent = Some(serial);
        window.frames.insert(serial, window.applied);
        while window.frames.len() > MAX_SENT {
            window.frames.pop_first();
        }
        let (size, scale) = self.sizes.get(&id).copied().unwrap_or(((0.0, 0.0), 1.0));
        let (size, scale) = (window.size.unwrap_or(size), window.scale.unwrap_or(scale));
        // The frame's time: now, as its commit has just met the program's frame.
        let at_us = crate::surfaces::now_us();
        let frame = AppFrame { id, serial, epoch: told.epoch, at_us, size, scale, motion: window.motion.unwrap_or(true), body, hints, done: true };
        let whole = matches!(frame.body, AppBody::Whole(_));
        let parts = parts(frame);
        let bytes: usize = parts.iter().map(|(_, n)| n).sum();
        let priority = if whole && bytes > WHOLE_LOW_BYTES { WHOLE_PRIORITY } else { SCENE_PRIORITY };
        let packed = parts.iter().map(|(part, n)| packed(part, *n)).sum();
        let out = parts.into_iter().map(|(frame, _)| Do::Client { id, msg: surface::ToClient::Scene(frame), priority }).collect();
        (out, packed)
    }

    /// An `Allow` of window `id` if its pace lets its `up_to` grow now.
    fn allow(&mut self, id: SurfaceId, now: Instant) -> Option<Do> {
        let window = self.windows.get_mut(&id).filter(|w| !w.gone && w.committed)?;
        let grant = self.pace.up_to(Lane::Scene(id), now);
        window.again = grant.again;
        if grant.up_to <= window.allowed {
            return None;
        }
        window.allowed = grant.up_to;
        Some(Do::Compositor(ToCompositor::Allow { id, up_to: grant.up_to }))
    }
}

impl Window {
    /// The program drew list `key` scrolled by the client's `serial` or a
    /// newer one: the hints on the copy say so, or say no list `key` any
    /// more (T55b: the page the client scrolled left the window).
    fn drew(&self, key: &str, serial: u32) -> bool {
        let Some(hints) = &self.hints else { return false };
        let of_key: Vec<u32> = hints
            .iter()
            .filter_map(|h| match h {
                Lenient::Known(Hint::Scroll { key: k, serial: s, .. }) if k == key => Some(*s),
                _ => None,
            })
            .collect();
        of_key.is_empty() || of_key.iter().any(|s| *s >= serial)
    }

    /// The oldest waiting frame, out of `waiting` and its bytes, with when it came.
    fn take_first(&mut self) -> Option<(u32, Checked, Instant)> {
        let (seq, (frame, bytes, came)) = self.waiting.pop_first()?;
        self.waiting_bytes -= bytes;
        Some((seq, frame, came))
    }

    /// The checked `frame`, which `came` then, into the copy: its body and
    /// hints as the client would get them in a delta (`None` when the copy
    /// cannot take it).
    fn apply(&mut self, id: SurfaceId, frame: Checked, came: Instant) -> Option<(AppBody, Option<Vec<Lenient<Hint>>>)> {
        let Checked { seq, body, hints, size, scale, motion, .. } = frame;
        self.applied = self.applied.max(seq);
        // The copy is the list of this frame on: so are its size and scale.
        self.size = size.or(self.size);
        self.scale = scale.or(self.scale);
        self.motion = motion.or(self.motion);
        let hints = match hints.map(|bytes| wire::decode::<Vec<Lenient<Hint>>>(&bytes)) {
            Some(Ok(hints)) => Some(hints),
            Some(Err(err)) => {
                tracing::warn!(window = id.0, seq, %err, "remote: a scene frame's checked hints do not read; the last ones hold");
                None
            }
            None => None,
        };
        let sent = body.clone();
        if let Err(err) = body.apply(&mut self.list) {
            tracing::warn!(window = id.0, seq, %err, "remote: a scene frame does not fit the daemon's copy; the next goes whole");
            self.synced = false;
            return None;
        }
        if hints.is_some() {
            self.hints.clone_from(&hints);
            self.hints_came = Some(came);
        }
        Some((AppBody::Delta(sent), hints))
    }
}

/// `frame` in messages of at most about `BATCH_BYTES` each, with the bytes
/// of each: the parts of a whole frame carry its list one after another,
/// those of a delta its `middle` with the same `front` and `back`; all of
/// one `id`, `serial` and generation, `done` on the last, the hints on the
/// last too (which may be bigger, within `wire::MAX_FRAME`).
fn parts(frame: AppFrame) -> Vec<(AppFrame, usize)> {
    let whole = size(&frame);
    if whole <= BATCH_BYTES {
        return vec![(frame, whole)];
    }
    let AppFrame { id, serial, epoch, at_us, size: points, scale, motion, body, hints, .. } = frame;
    let one = |body: AppBody, hints: Option<Vec<Lenient<Hint>>>, done: bool| {
        AppFrame { id, serial, epoch, at_us, size: points, scale, motion, body, hints, done }
    };
    let (kept, pieces) = match body {
        AppBody::Whole(list) => (None, list),
        AppBody::Delta(Delta { front, back, middle }) => (Some((front, back)), middle),
        packed @ AppBody::Packed(_) => return vec![(one(packed, hints, true), whole)],
    };
    let mut groups: Vec<Vec<Lenient<Piece>>> = vec![Vec::new()];
    let mut filled = 0;
    for piece in pieces {
        let bytes = wire::encode(&piece).map_or(0, |b| b.len());
        if filled + bytes > BATCH_BYTES - PART_ROOM && groups.last().is_some_and(|g| !g.is_empty()) {
            groups.push(Vec::new());
            filled = 0;
        }
        filled += bytes;
        if let Some(group) = groups.last_mut() {
            group.push(piece);
        }
    }
    let (last, mut hints) = (groups.len() - 1, hints);
    groups
        .into_iter()
        .enumerate()
        .map(|(n, group)| {
            let body = match kept {
                Some((front, back)) => AppBody::Delta(Delta { front, back, middle: group }),
                None => AppBody::Whole(group),
            };
            let part = one(body, if n == last { hints.take() } else { None }, n == last);
            let bytes = size(&part);
            (part, bytes)
        })
        .collect()
}

/// zstd's level of [`packed`]: the cheapest, for a count on every frame.
const COUNT_LEVEL: i32 = 1;

/// The bytes on the wire of `part`, `bytes` as the client's message, once
/// the window's stream writer packs its body (`Client`, `takes.packed`).
/// Why a count of its own: the writer packs in its task, after the pace
/// is asked, with the stream's history. Alone, without history and at
/// level 1, the body as a rule packs larger than there: the count errs
/// on the side of the pace. `bytes` when zstd fails.
fn packed(part: &AppFrame, bytes: usize) -> usize {
    let counted = wire::encode(&part.body).map_err(|err| err.to_string()).and_then(|cbor| {
        let packed = zstd::bulk::compress(&cbor, COUNT_LEVEL).map_err(|err| err.to_string())?;
        Ok(bytes.saturating_sub(cbor.len()) + packed.len())
    });
    counted.unwrap_or_else(|err| {
        tracing::warn!(id = part.id.0, serial = part.serial, %err, bytes, "remote: a scene frame's bytes after zstd not counted; counted before it");
        bytes
    })
}

/// The bytes of `frame` as the client's message (`surface::ToClient::Scene`).
fn size(frame: &AppFrame) -> usize {
    #[derive(serde::Serialize)]
    enum ToClient<'a> {
        Scene(&'a AppFrame),
    }
    wire::encode(&ToClient::Scene(frame)).map_or_else(
        |err| {
            tracing::warn!(id = frame.id.0, serial = frame.serial, %err, "remote: a scene frame does not encode");
            0
        },
        |bytes| bytes.len(),
    )
}

/// Whether the program's message `bytes` comes with a descriptor
/// (`ToDaemon::Bitmap`, its sealed memfd), read from its CBOR's heads.
pub fn carries_fd(bytes: &[u8]) -> bool {
    value(bytes, &key("Bitmap")).is_some_and(|v| v.is_some())
}

/// The CBOR items of a frame's `Delta.middle` at every level, from their
/// heads alone; 0 for a message that is no frame, `None` when they cannot
/// be counted.
fn middle(bytes: &[u8]) -> Option<u64> {
    let Some(frame) = value(bytes, &key("Frame"))? else { return Some(0) };
    let Some(body) = value(frame, &key("body"))? else { return Some(0) };
    let Some(middle) = value(body, &key("middle"))? else { return Some(0) };
    apps::walk(middle).map(|(n, _)| n)
}

/// A short CBOR text, as a map's key is on the wire.
fn key(name: &str) -> Vec<u8> {
    let mut bytes = vec![0x60 | name.len() as u8];
    bytes.extend_from_slice(name.as_bytes());
    bytes
}

/// The value under `key` (its CBOR) of the map `bytes` begin with, from
/// the items' heads alone; `Some(None)` when they begin with no map or it
/// has no such key, `None` when the items cannot be walked.
fn value<'a>(bytes: &'a [u8], key: &[u8]) -> Option<Option<&'a [u8]>> {
    let (&first, _) = bytes.split_first()?;
    if first >> 5 != 5 {
        return Some(None);
    }
    let width = match first & 0x1f {
        0..=23 => 0,
        24 => 1,
        25 => 2,
        26 => 4,
        27 => 8,
        _ => return None,
    };
    let pairs = match width {
        0 => u64::from(first & 0x1f),
        _ => bytes.get(1..1 + width)?.iter().fold(0, |n, b| n << 8 | u64::from(*b)),
    };
    let mut at = 1 + width;
    for _ in 0..pairs {
        let (_, k) = apps::walk(bytes.get(at..)?)?;
        let found = bytes.get(at..at + k)? == key;
        at += k;
        let (_, v) = apps::walk(bytes.get(at..)?)?;
        if found {
            return Some(bytes.get(at..at + v));
        }
        at += v;
    }
    Some(None)
}

#[cfg(test)]
mod tests;

/// `hints` told `since` (wall time) after their frame came: the motions
/// among them (`Turn`, `Wave`) that much further in, in motion time
/// (`NOVA_SLOW_MOTION`), as the program would say them now. A client that
/// knows the event already plays it from when it first heard it, so a
/// later `ago_ms` takes no time from it twice (audit 7).
fn aged(hints: Vec<Lenient<Hint>>, since: Duration) -> Vec<Lenient<Hint>> {
    let by = u32::try_from(nova_anim::clock::span(since).as_millis()).unwrap_or(u32::MAX);
    if by == 0 {
        return hints;
    }
    hints
        .into_iter()
        .map(|h| match h {
            Lenient::Known(Hint::Turn { event, ago_ms, page, area, side, leaving }) => {
                Lenient::Known(Hint::Turn { event, ago_ms: ago_ms.saturating_add(by), page, area, side, leaving })
            }
            Lenient::Known(Hint::Wave { event, ago_ms, cells }) => Lenient::Known(Hint::Wave { event, ago_ms: ago_ms.saturating_add(by), cells }),
            other => other,
        })
        .collect()
}
