// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The windows, drawn by the client: where each rests and what its frame
//! shows come from the server ([`WindowsModel`]); how they move is this
//! side's — the motions the server started ([`WinStart`]) start here too,
//! on the compositor's own state ([`nova_shell_live::windows::Poses`]): a
//! window grows in, a closed one shrinks away as it fades, tiles glide,
//! a window morphs to a new size, a frame lights up by focus, a new tab's
//! drop flies to it ([`nova_shell_live::tab_drops`]), desktops slide by
//! ([`desks`]), a window flies into its Dock icon and back out of it
//! ([`minimize`], once its pixels are here), a new tab's screen opens in
//! a circle over the tab before ([`reveal`]). The frames
//! are laid out with the shell's own code ([`build_windows`]), so a title
//! bar's buttons light up under this pointer at once, and the windows'
//! pixels go where their poses put them ([`Drawn::places`]).
//!
//! A window pressed by its title bar moves with the pointer from the
//! press, before the server has heard of it ([`LocalWindows::click`]); the
//! server's drag takes over once its frames say it drags
//! ([`Drawn::drag`]). One pressed by its edge grows with the pointer here
//! too, its pixels stretched until the app draws the new size, as the
//! server resizes it on the same press. At rest nothing here asks for a frame.

mod desks;
mod reveal;

use super::dock::BitmapOf;
use desks::{DeskSlide, Slid};
use super::parts::Drawn;
use nova_anim::RectF;
use nova_core::WindowId;
use nova_paint::{Measure, Prim};
use nova_remote_protocol::scene::local::windows::{RestWindow, WinStart, WindowsModel};
use nova_remote_protocol::scene::local::{Look, Model};
use nova_remote_protocol::scene::Place;
use nova_remote_protocol::Input;
use nova_remote_protocol::surface::SurfaceId;
use nova_shell_live::desks::slide::Swipe;
use nova_shell_live::dialogs::{DialogMotion, Shown};
use nova_shell_live::spark::SparkMotion;
use nova_shell_live::tab_drops::TabDrops;
use nova_shell_live::windows::minimize::{self, Flights, Placed, Way};
use nova_shell_live::windows::{Origin, Pose, Poses, Shot, MIN_FRAME};
use nova_shell_ui::{build_windows, windows_alone, Action, Edge, Hit, Scene, ShellInput, Spark, TabInfo, WinInfo};
use std::time::{Duration, Instant};

/// How long a window let go from a drag the server never heard of stays
/// where it was let go before it is drawn where the server has it: past
/// a round trip on any usable link (the server moves it on the press and
/// the motions it has by then).
const LET_GO: Duration = Duration::from_secs(1);

/// How long a window shown again waits for its pixels before it flies out
/// of the Dock without them: a lost `Resend`, or a server that never sends,
/// would leave it unseen for good.
const PIXELS_WAIT: Duration = Duration::from_secs(1);

/// The id under which the app keeps the texture `surface` had at its old
/// size once it starts at a new one, for a morph to draw: never the id of
/// a surface the server streams. The client places it as the old picture
/// of a morphing window, the app lets it go once nothing places it.
/// The top bit marks it: the server's ids count up from one.
pub fn old_size(surface: SurfaceId) -> SurfaceId {
    SurfaceId(surface.0 | 1 << 63)
}

/// The pictures a morphing window is drawn as (`morph_pictures`): its
/// pixels of the old size, then its own once its app drew the new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Picture {
    Old,
    New,
}

/// The compositor's picture of `rest`'s content (its root surface) with
/// its frame `frame` big: inside the frame, the margins less than nothing.
fn content_shot(rest: Option<&RestWindow>, frame: (f32, f32), picture: Picture) -> Shot<Picture> {
    let Some((w, s)) = rest.and_then(|w| Some((w, w.surfaces.iter().find(|s| s.root)?))) else {
        return Shot { picture, frame, margins: [0.0; 4] };
    };
    let (cx, cy) = (w.content.0 + s.at.0, w.content.1 + s.at.1);
    let (fw, fh) = frame;
    Shot { picture, frame, margins: [-cx, -cy, -(fw - cx - s.size.0), -(fh - cy - s.size.1)] }
}

/// What stays of a closed window while it goes: where it was, as it was.
#[derive(Debug)]
struct Closing(RestWindow);

/// A window flying into its Dock icon or out of it: as it was where it
/// rests, and where its picture stands (its frame and the room its shadow
/// takes, as the compositor's flying picture: `nova-comp/src/render/framed.rs`).
#[derive(Debug)]
struct Flying {
    rest: RestWindow,
    place: RectF,
}

impl Placed for Flying {
    fn place(&self) -> RectF {
        self.place
    }
}

/// A window held by its title bar (or its edge), before or after the server drags it.
#[derive(Debug, Clone, Copy)]
struct Held {
    window: WindowId,
    /// The edge it is resized by; none when it moves.
    edge: Option<Edge>,
    /// Where the press was, and the window's frame then.
    from: (f32, f32),
    frame: RectF,
    /// Where the pointer is now (or was let go, and when).
    hand: (f32, f32),
    let_go: Option<Instant>,
}

#[derive(Default)]
pub struct LocalWindows {
    model: Option<WindowsModel>,
    poses: Poses<Picture, Closing>,
    /// The serial of the last start begun here.
    started: u64,
    /// «Меньше движения» is off, as the look last said.
    motion: bool,
    /// The pointer on a window's frame; none off it.
    pointer: Option<(f32, f32)>,
    /// A window held by its title bar here.
    held: Option<Held>,
    /// A window the server drags, and how far ahead of its frame this
    /// side's pointer is ([`Drawn::drag`]).
    dragged: Option<(WindowId, (f32, f32))>,
    /// The windows as last posed, and their last layout.
    posed: Vec<(WinInfo, Vec<Place>)>,
    laid: Scene,
    /// The flying windows' prims, as last drawn ([`LocalWindows::over`]).
    over: Vec<Prim>,
    theme_radius: f32,
    /// The light round the windows that wear it while an agent works.
    spark: SparkMotion,
    /// Dialogs growing in, the windows under modal ones darkening, and
    /// when they last moved.
    dialogs: DialogMotion,
    dialogs_moved: Option<Instant>,
    /// New tabs coming in: each drop flies on this clock and its tab is
    /// shown once it is over the tab and the server has shown it too;
    /// when they last moved.
    tab_drops: TabDrops,
    tabs_shown: Vec<WindowId>,
    tabs_moved: Option<Instant>,
    /// The desktops' strip, while it slides.
    desk_slide: DeskSlide,
    /// Windows flying into their Dock icon or out of it, on this clock.
    flights: Flights<Flying>,
    /// Windows shown again whose pixels are not here yet, the icon each
    /// flies out of once they are, and since when it waits ([`PIXELS_WAIT`]);
    /// their pixels placed unseen meanwhile, so that the server sends them.
    waiting: Vec<(WindowId, RectF, Instant)>,
    unseen: Vec<Place>,
    /// The surfaces whose pixels this side has; none until it is told
    /// (then every window is taken to have its own).
    have: Option<Vec<SurfaceId>>,
    /// The room a window's shadow takes round its frame, as the look last said.
    reach: [f32; 4],
    /// A new tab's screen opening, and the pictures its circle cuts now.
    revealing: Option<reveal::Revealing>,
    cuts: Vec<(SurfaceId, nova_shell_live::windows::tab_reveal::Cut)>,
}

impl std::fmt::Debug for LocalWindows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalWindows").field("windows", &self.model.as_ref().map(|m| m.windows.len())).field("started", &self.started).finish()
    }
}

impl LocalWindows {
    /// Whether this side has the pixels of `rest`'s own surface.
    fn has_pixels(&self, rest: &RestWindow) -> bool {
        let Some(have) = &self.have else { return true };
        rest.surfaces.iter().filter(|s| s.root).all(|s| have.contains(&s.surface))
    }

    /// `rest` sets off `way` at `now`, to or from the icon at `icon`.
    fn fly(&mut self, rest: RestWindow, way: Way, icon: RectF, now: Instant) {
        let [left, top, right, bottom] = if rest.shadow { self.reach } else { [0.0; 4] };
        let f = rest.frame;
        let place = RectF::new(f.x - left, f.y - top, f.w + left + right, f.h + top + bottom);
        self.flights.launch(rest.id, way, Flying { rest, place }, icon, now, self.motion);
    }

    /// Window `id` is shown again out of `icon` (`since` then): it flies
    /// at `now` once its pixels are here (or it still flies, its texture
    /// with it), and waits for them till then, at most [`PIXELS_WAIT`].
    fn restored(&mut self, id: WindowId, icon: RectF, since: Instant, now: Instant) {
        self.waiting.retain(|(w, ..)| *w != id);
        let Some(rest) = self.model.iter().flat_map(|m| &m.windows).find(|w| w.id == id).cloned() else { return };
        let late = now.saturating_duration_since(since) >= PIXELS_WAIT;
        if late || self.has_pixels(&rest) || self.flights.iter().any(|f| f.id == id) {
            self.fly(rest, Way::FromDock, icon, now);
        } else {
            self.waiting.push((id, icon, since));
        }
    }

    /// Window `fl` as its flight draws it now (`at`), its pixels with it:
    /// as the compositor's flying picture of it (`nova-comp` render/framed.rs
    /// `framed_at`), its frame lit as the focused one's, no scrim over it.
    fn flown(&self, fl: &Flying, at: minimize::Pose) -> (WinInfo, Vec<Place>) {
        let rest = &fl.rest;
        let map = |r: RectF| within(fl.place, at.rect, r);
        let pose = Pose { scale: at.rect.w / fl.place.w.max(1.0), alpha: at.alpha, ..Pose::REST };
        let (mut info, mut places) = self.pose(rest, pose, None, false, Slid::REST);
        info.frame = map(rest.frame);
        info.input = map(rest.input);
        info.focused = true;
        info.lit = 1.0;
        info.shade = 0.0;
        info.spark = None;
        info.tab_drop = None;
        let (cx, cy) = (rest.frame.x + rest.content.0, rest.frame.y + rest.content.1);
        for (p, s) in places.iter_mut().zip(&rest.surfaces) {
            p.rect = map(RectF::new(cx + s.at.0, cy + s.at.1, s.size.0, s.size.1));
        }
        (info, places)
    }

    /// The windows flying into their Dock icon or out of it, as the last
    /// [`Drawn::prims`] drew them: over the rest of the screen, the Dock
    /// and the bar with it, as NovaOS draws its flights over the scene
    /// (`nova-comp/src/render.rs`), not among the windows' prims.
    pub fn over(&self) -> Vec<Prim> {
        self.over.clone()
    }

    /// The dialogs the server shows, each over its window.
    fn shown_dialogs(&self) -> Vec<Shown> {
        let windows = self.model.iter().flat_map(|m| &m.windows);
        windows.filter(|w| w.dialog).filter_map(|w| Some(Shown { id: w.id, parent: w.parent?, modal: w.modal })).collect()
    }

    /// Dialogs grow in and scrims fade to `now`, as the compositor's do:
    /// whether any still moves. With no dialogs and nothing fading, nothing.
    fn step_dialogs(&mut self, now: Instant) -> bool {
        let shown = self.shown_dialogs();
        if shown.is_empty() && self.dialogs.is_empty() {
            self.dialogs_moved = None;
            return false;
        }
        let dt = nova_anim::clock::since(self.dialogs_moved, now);
        self.dialogs_moved = Some(now);
        self.dialogs.step(&shown, dt, self.motion)
    }

    /// The drops fly to `now`; a tab is shown once its drop is over it and
    /// the server showed it (its terminal drew). Whether any still moves.
    fn step_tab_drops(&mut self, now: Instant) -> bool {
        if self.tab_drops.is_empty() {
            self.tabs_moved = None;
            self.tabs_shown.clear();
            return false;
        }
        let model = self.model.as_ref();
        let tabs = |id| tabs_of(model, id);
        let due: Vec<WindowId> = self.tab_drops.due(&tabs).into_iter().filter(|to| self.tabs_shown.contains(to)).collect();
        for to in due {
            self.tab_drops.shown(to, self.motion);
            self.tabs_shown.retain(|t| *t != to);
        }
        let dt = nova_anim::clock::since(self.tabs_moved, now);
        self.tabs_moved = Some(now);
        self.tab_drops.step(dt, &tabs)
    }

    /// Begin the motions of `starts` this side has not begun, `old` the
    /// windows before the model that brought them.
    fn start(&mut self, starts: &[(u64, WinStart)], old: &[RestWindow], at: Instant) {
        let motion = self.motion;
        let now: Vec<(WindowId, RectF)> = self.model.iter().flat_map(|m| m.windows.iter().map(|w| (w.id, w.frame))).collect();
        let from = self.started;
        for (serial, start) in starts.iter().filter(|(n, _)| *n > from) {
            self.started = *serial;
            match start {
                WinStart::Mapped { id, shown, from } => {
                    let from = from.map(|(scale, dx, dy)| Origin { scale, shift: (dx, dy) });
                    _ = self.poses.mapped(*id, *shown, from, motion);
                }
                WinStart::Closed(id) => {
                    if let Some(w) = old.iter().chain(self.model.iter().flat_map(|m| &m.windows)).find(|w| w.id == *id) {
                        self.poses.close(*id, Closing(w.clone()), motion);
                    }
                }
                WinStart::Morph { id, from, to } => {
                    let was = old.iter().chain(self.model.iter().flat_map(|m| &m.windows)).find(|w| w.id == *id);
                    let old = content_shot(was, (from.w, from.h), Picture::Old);
                    self.poses.morph(*id, *from, *to, Some(old), motion);
                }
                WinStart::Relaid { before } => _ = self.poses.relaid(before, &now, motion),
                WinStart::TabDrop { from, to } => self.tab_drops.start(*from, *to, motion),
                WinStart::TabShown(to) => self.tabs_shown.push(*to),
                WinStart::Desk { from, to, look } => self.desk_slide.switched(*from, *to, *look, motion),
                WinStart::DeskBump { at, toward_right } => self.desk_slide.bump(*at, *toward_right),
                WinStart::Minimized { id, icon } => {
                    self.waiting.retain(|(w, ..)| w != id);
                    if let Some(w) = old.iter().chain(self.model.iter().flat_map(|m| &m.windows)).find(|w| w.id == *id).cloned() {
                        self.fly(w, Way::ToDock, *icon, at);
                    }
                }
                WinStart::Restored { id, icon } => self.restored(*id, *icon, at, at),
                WinStart::TabReveal { id, event, ago_ms } => self.reveal(*id, *event, *ago_ms, old, at),
            }
        }
    }

    /// The hand's shift of window `id`: the server's drag, or a hold here.
    fn shift(&self, id: WindowId) -> (f32, f32) {
        if let Some((_, by)) = self.dragged.filter(|(w, _)| *w == id) {
            return by;
        }
        match self.held.filter(|h| h.window == id && h.edge.is_none()) {
            Some(h) => (h.hand.0 - h.from.0, h.hand.1 - h.from.1),
            None => (0.0, 0.0),
        }
    }

    /// Window `rest` as drawn now, its pixels' places with it.
    /// `slid`: where its desktop is drawn ([`Slid::REST`] at rest).
    fn pose(&self, rest: &RestWindow, pose: Pose, morph: Option<RectF>, closing: bool, slid: Slid) -> (WinInfo, Vec<Place>) {
        let (dx, dy) = self.shift(rest.id);
        let at = morph.unwrap_or(rest.frame);
        let at = slid.place(RectF::new(at.x + dx, at.y + dy, at.w, at.h));
        let pose = Pose { scale: pose.scale * slid.scale, alpha: pose.alpha * slid.alpha, ..pose };
        let frame = posed(at, pose);
        // The reach moves with the frame (an app's own frame less its shadow).
        let (ix, iy) = (rest.input.x + frame.x - rest.frame.x, rest.input.y + frame.y - rest.frame.y);
        let input = if rest.input == rest.frame { frame } else { RectF::new(ix, iy, rest.input.w, rest.input.h) };
        let info = WinInfo {
            id: rest.id,
            frame,
            title: rest.title.clone(),
            app_id: rest.app_id.clone(),
            focused: rest.focused && !closing,
            maximized: rest.maximized,
            fullscreen: rest.fullscreen,
            decorated: rest.decorated,
            strip: rest.strip,
            clear: rest.clear,
            shadow: rest.shadow,
            input,
            dialog: rest.dialog,
            alpha: pose.alpha,
            shade: self.dialogs.shade(rest.id),
            scale: pose.scale,
            lit: if closing { 0.0 } else { self.poses.lit(rest.id, rest.focused) },
            picture: false,
            spark: self.spark.light().filter(|_| rest.spark && !closing).map(|l| Spark { at: l.at, glow: l.glow }),
            tabs: rest.tabs.iter().map(|(id, title)| TabInfo { id: *id, title: title.clone() }).collect(),
            tab_drop: self.tab_drops.look(rest.id, &|id| tabs_of(self.model.as_ref(), id)),
        };
        // A morphing window's pixels stretch to its frame; a posed one's scale about it.
        let (kx, ky) = match morph {
            Some(m) if rest.frame.w > 0.0 && rest.frame.h > 0.0 => (m.w / rest.frame.w, m.h / rest.frame.h),
            _ => (pose.scale, pose.scale),
        };
        let (cx, cy) = (frame.x + rest.content.0, frame.y + rest.content.1);
        let places = rest
            .surfaces
            .iter()
            .map(|s| Place {
                window: rest.id,
                surface: s.surface,
                rect: RectF::new(cx + s.at.0 * kx, cy + s.at.1 * ky, s.size.0 * kx, s.size.1 * ky),
                radius: if s.root && (rest.decorated || rest.dialog) { self.theme_radius } else { 0.0 },
                alpha: pose.alpha,
            })
            .collect();
        (info, places)
    }

    /// Morphing window `rest`, its frame drawn at `frame` and as opaque as
    /// `alpha`: its pictures' places, bottom first, as the compositor's
    /// layers. The old picture is the texture the app kept of the old
    /// size ([`old_size`]), its own pixels until then; none when neither
    /// is here (its pixels then stretch to the frame, as before).
    fn morph_places(&self, rest: &RestWindow, frame: RectF, alpha: f32) -> Option<Vec<Place>> {
        let root = rest.surfaces.iter().find(|s| s.root)?;
        let (own, kept) = (root.surface, old_size(root.surface));
        let here = |s: SurfaceId| self.have.as_ref().is_none_or(|h| h.contains(&s));
        if !here(own) && !here(kept) {
            return None;
        }
        let old = if self.have.as_ref().is_some_and(|h| h.contains(&kept)) { kept } else { own };
        let radius = if rest.decorated || rest.dialog { self.theme_radius } else { 0.0 };
        let layers = self.poses.morph_pictures(rest.id, frame).into_iter();
        let places = layers.map(|(p, rect, a)| Place { window: rest.id, surface: if *p == Picture::Old { old } else { own }, rect, radius, alpha: a * alpha });
        Some(places.collect())
    }

    /// The frame of window `id` resized here by the hand, while it is.
    fn resized(&self, id: WindowId) -> Option<RectF> {
        let h = self.held.filter(|h| h.window == id)?;
        Some(resize(h.frame, h.edge?, (h.hand.0 - h.from.0, h.hand.1 - h.from.1)))
    }

    /// The hit under the pointer that a window's frame lights.
    fn hovered(&self) -> Option<Hit> {
        let (x, y) = self.pointer?;
        self.laid.top_hit(x, y).filter(|h| frames(&h.action)).cloned()
    }

    /// No window at `at`, nor its edges: the bare desktop, as far as the
    /// windows go (the bar and the dock are not theirs to tell).
    pub fn bare(&self, (x, y): (f32, f32)) -> bool {
        let under = |r: RectF| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h;
        !self.laid.hits.iter().any(|h| !matches!(h.action, Action::Layers(_)) && under(h.rect))
    }

    /// Two fingers on the Mac's trackpad carry the desktops' strip of the
    /// screen `screen` (`swipe`, at the Mac's time `at`, as
    /// `nova-remote-app/src/input.rs` gives it), from the desktop it shows.
    /// As they lift toward another desktop: the `Input::Desk` for the server.
    pub fn swipe(&mut self, swipe: Swipe, at: Duration, screen: &str) -> Option<Input> {
        match swipe {
            Swipe::Start { dx } => {
                let desks = &self.model.as_ref()?.desks;
                // An older server's desktops (none counted) slide in its frames.
                if desks.count > 0 {
                    self.desk_slide.swipe_start(desks.shown, desks.count, dx, at);
                }
            }
            Swipe::Move { dx } => self.desk_slide.swipe_move(dx, at),
            Swipe::End { cancelled } => return self.desk_slide.swipe_end(cancelled, self.motion, screen),
            Swipe::None => {}
        }
        None
    }
}

/// What of a window's frame answers the pointer here: its title bar and
/// its buttons, not its content (the app's) nor its edges.
/// The tabs, in order, of the window `id` is a tab of, as the server has them.
/// The window `id` is a dialog of, through its parents, in `windows`; `id`
/// itself when it is no dialog.
fn root_of(windows: &[RestWindow], mut id: WindowId) -> WindowId {
    // A parent the model does not have, or a loop of them, ends the way up.
    for _ in 0..windows.len() {
        match windows.iter().find(|w| w.id == id).and_then(|w| w.parent) {
            Some(parent) => id = parent,
            None => break,
        }
    }
    id
}

fn tabs_of(model: Option<&WindowsModel>, id: WindowId) -> Option<Vec<WindowId>> {
    let windows = model.into_iter().flat_map(|m| &m.windows);
    windows.map(|w| w.tabs.iter().map(|(t, _)| *t).collect::<Vec<_>>()).find(|tabs| tabs.contains(&id))
}

fn frames(action: &Action) -> bool {
    !matches!(action, Action::Client(_) | Action::Resize(..) | Action::Layers(_))
}

/// The server's frame is the one drawn here, give or take a point.
fn near(a: RectF, b: RectF) -> bool {
    [(a.x, b.x), (a.y, b.y), (a.w, b.w), (a.h, b.h)].iter().all(|(p, q)| (p - q).abs() <= 1.0)
}

/// `frame` with its `edge` moved by `by`, no smaller than [`MIN_FRAME`]
/// (the opposite edge stays), as the compositor's resize grab moves it.
fn resize(frame: RectF, edge: Edge, (dx, dy): (f32, f32)) -> RectF {
    let (left, right, top, bottom) = match edge {
        Edge::Left => (true, false, false, false),
        Edge::Right => (false, true, false, false),
        Edge::Top => (false, false, true, false),
        Edge::Bottom => (false, false, false, true),
        Edge::TopLeft => (true, false, true, false),
        Edge::TopRight => (false, true, true, false),
        Edge::BottomLeft => (true, false, false, true),
        Edge::BottomRight => (false, true, false, true),
    };
    let w = if left { frame.w - dx } else if right { frame.w + dx } else { frame.w }.max(MIN_FRAME.0);
    let h = if top { frame.h - dy } else if bottom { frame.h + dy } else { frame.h }.max(MIN_FRAME.1);
    let x = if left { frame.x + frame.w - w } else { frame.x };
    let y = if top { frame.y + frame.h - h } else { frame.y };
    RectF::new(x, y, w, h)
}

/// Where `r` (on the picture `pic` at rest) is when the picture is drawn at `at`.
fn within(pic: RectF, at: RectF, r: RectF) -> RectF {
    let (kx, ky) = (at.w / pic.w.max(1.0), at.h / pic.h.max(1.0));
    RectF::new(at.x + (r.x - pic.x) * kx, at.y + (r.y - pic.y) * ky, r.w * kx, r.h * ky)
}

/// `frame` as `pose` draws it: its size about its middle, lower by its
/// drop, off by its glide (`nova-comp/src/render/windows.rs`'s `posed`).
fn posed(frame: RectF, pose: Pose) -> RectF {
    let (w, h) = (frame.w * pose.scale, frame.h * pose.scale);
    let (sx, sy) = pose.shift;
    RectF::new(frame.x + (frame.w - w) / 2.0 + sx, frame.y + (frame.h - h) / 2.0 + pose.drop + sy, w, h)
}

impl Drawn for LocalWindows {
    fn model(&mut self, model: Model, now: Instant) {
        let Model::Windows(model) = model else { return };
        let first = self.model.is_none();
        let old = self.model.replace(*model).map(|m| m.windows).unwrap_or_default();
        let Some(new) = &self.model else { return };
        let starts = new.starts.clone();
        let focused = new.windows.iter().rev().find(|w| w.focused).map(|w| w.id);
        let tabs: Vec<(WindowId, Vec<WindowId>)> = new.windows.iter().map(|w| (w.id, w.tabs.iter().map(|(t, _)| *t).collect())).collect();
        let ids: Vec<WindowId> = new.windows.iter().map(|w| w.id).collect();
        self.desk_slide.model(new.desks.look, now);
        self.start(&starts, &old, now);
        self.poses.forget(|id| ids.contains(&id));
        let same_frame = |was: WindowId, now: WindowId| tabs.iter().any(|(id, t)| *id == now && t.contains(&was));
        // The focus the client came to was there before it: lit as it stays,
        // and so are the dialogs it came to, grown in over their dark windows.
        if first {
            self.poses.focus_found(focused);
            let shown = self.shown_dialogs();
            self.dialogs.step(&shown, 0.0, self.motion);
            self.dialogs.settle();
        } else {
            self.poses.focus(focused, same_frame, self.motion);
        }
        // A window let go here stays there until the server has moved it.
        if let Some(h) = self.held.filter(|h| h.let_go.is_some()) {
            let now = self.model.as_ref().and_then(|m| m.windows.iter().find(|w| w.id == h.window)).map(|w| w.frame);
            // A move: once the server moved it. A resize, which the server
            // followed all along: once it has the size let go at.
            let done = match (now, h.edge) {
                (None, _) => true,
                (Some(f), None) => f != h.frame,
                (Some(f), Some(edge)) => near(f, resize(h.frame, edge, (h.hand.0 - h.from.0, h.hand.1 - h.from.1))),
            };
            if done {
                self.held = None;
            }
        }
    }

    fn prims(&mut self, look: &Look, m: &mut dyn Measure, _bitmap_of: &mut BitmapOf, now: Instant) -> Vec<Prim> {
        self.motion = look.motion;
        self.theme_radius = look.theme.radius.outer;
        self.reach = nova_shell_ui::shadow_reach(&look.theme, look.mode);
        if self.held.and_then(|h| h.let_go).is_some_and(|at| now.saturating_duration_since(at) >= LET_GO) {
            self.held = None;
        }
        let Some(model) = &self.model else {
            self.posed.clear();
            self.unseen.clear();
            self.laid = Scene::default();
            self.over.clear();
            self.cuts.clear();
            return Vec::new();
        };
        let mut posed: Vec<(WinInfo, Vec<Place>)> = Vec::new();
        let mut unseen = Vec::new();
        // The desktop shown (the one a swipe not answered yet went to), or
        // those the strip shows while it slides.
        let zone = model.zone;
        let screen = RectF::new(0.0, 0.0, zone.x + zone.w, zone.y + zone.h);
        let desks = &model.desks;
        let shown = self.desk_slide.shown(desks.count, self.motion);
        let at_rest = self.desk_slide.told().unwrap_or(desks.shown);
        let shown = shown.map_or_else(|| vec![(at_rest, Slid::REST)], |s| s.iter().map(|s| (s.workspace, Slid::of(s, screen))).collect());
        for (desk, slid) in shown {
            let others = desks.others.iter().find(|(w, _)| *w == desk).map(|(_, windows)| windows);
            let windows = if desk == desks.shown { Some(&model.windows) } else { others };
            let windows = windows.map_or(&[][..], |w| &w[..]);
            for rest in windows {
                // Its flight draws it; or it waits for its pixels, unseen,
                // and so do the dialogs of a window on its way out of the
                // Dock or waiting to set off, as NovaOS hides them until it
                // lands (`nova-comp` render/windows.rs `drawn_on`).
                if self.flights.iter().any(|f| f.id == rest.id) {
                    continue;
                }
                let root = root_of(windows, rest.id);
                let out = self.flights.iter().any(|f| f.id == root && f.way == Way::FromDock);
                if out || self.waiting.iter().any(|(w, ..)| *w == rest.id || *w == root) {
                    unseen.extend(self.pose(rest, Pose { alpha: 0.0, ..Pose::REST }, None, false, slid).1);
                    continue;
                }
                let pose = if rest.dialog {
                    let (scale, alpha) = self.dialogs.pose(rest.id);
                    Pose { scale, alpha, ..Pose::REST }
                } else {
                    self.poses.pose(rest.id)
                };
                let morphing = self.poses.morphing(rest.id).filter(|_| self.resized(rest.id).is_none() && !rest.dialog);
                let morph = self.resized(rest.id).or(morphing).filter(|_| !rest.dialog);
                let (info, mut places) = self.pose(rest, pose, morph, false, slid);
                if let Some(layers) = morphing.and_then(|_| self.morph_places(rest, info.frame, info.alpha)) {
                    places = layers;
                }
                posed.push((info, places));
            }
        }
        self.cut(&look.theme, &mut posed, now);
        for (Closing(rest), pose) in self.poses.closed() {
            posed.push(self.pose(rest, pose, None, true, Slid::REST));
        }
        let windows: Vec<WinInfo> = posed.iter().map(|(w, _)| w.clone()).collect();
        // A flying window is a picture on top of them: drawn, never pressed.
        let flown: Vec<(WinInfo, Vec<Place>)> = self.flights.iter().map(|f| self.flown(&f.picture, self.flights.pose(f))).collect();
        let flying: Vec<WinInfo> = flown.iter().map(|(w, _)| w.clone()).collect();
        posed.extend(flown);
        let hover = self.hovered();
        let input = ShellInput {
            windows: &windows,
            blur: look.blur,
            hover: hover.as_ref(),
            pointer: self.pointer.unwrap_or((0.0, 0.0)),
            ..ShellInput::bare((zone.x + zone.w, zone.y + zone.h), zone, &look.theme, look.mode, look.solid)
        };
        self.laid = build_windows(&input, m);
        let pictures = ShellInput { windows: &flying, hover: None, ..input };
        self.over = windows_alone(&pictures, m);
        self.posed = posed;
        self.unseen = unseen;
        self.laid.prims.clone()
    }

    fn step(&mut self, now: Instant) -> bool {
        // A window that waited too long for its pixels flies without them.
        for (id, icon, since) in std::mem::take(&mut self.waiting) {
            self.restored(id, icon, since, now);
        }
        // The light runs as the compositor's would: an agent works, a window wears it, motion on.
        let on = self.motion && self.model.as_ref().is_some_and(|m| m.spark && m.windows.iter().any(|w| w.spark));
        let lit = self.spark.tick(on, now);
        let flying = self.flights.tick(now);
        let moving = self.poses.step(now).is_some_and(|s| s.moving) | lit | self.step_dialogs(now) | self.step_tab_drops(now);
        moving | self.desk_slide.step(now) | flying | self.step_reveal(now)
    }

    fn next(&self, now: Instant) -> Option<Instant> {
        let pixels = self.waiting.iter().map(|(_, _, since)| *since + PIXELS_WAIT).filter(|at| *at > now).min();
        // A window let go that the server did not move goes back where the
        // server has it: no frame of the server comes to draw that.
        let let_go = self.held.and_then(|h| h.let_go).map(|at| at + LET_GO);
        pixels.into_iter().chain(self.desk_slide.next(now)).chain(let_go).min()
    }

    fn takes_pointer(&self, at: (f32, f32)) -> bool {
        let held = self.held.is_some_and(|h| h.let_go.is_none());
        held || self.laid.top_hit(at.0, at.1).is_some_and(|h| frames(&h.action) || matches!(h.action, Action::Resize(..)))
    }

    fn pointer(&mut self, at: Option<(f32, f32)>, _now: Instant) -> bool {
        let before = self.hovered();
        self.pointer = at;
        let mut changed = self.hovered() != before;
        if let (Some(h), Some(at)) = (self.held.as_mut().filter(|h| h.let_go.is_none()), at) {
            changed |= h.hand != at;
            h.hand = at;
        }
        changed
    }

    fn click(&mut self, at: (f32, f32), _now: Instant) -> Option<(f32, f32)> {
        let hit = self.laid.top_hit(at.0, at.1)?;
        let (id, edge) = match hit.action {
            Action::Grab(id) => (id, None),
            Action::Resize(id, edge) => (id, Some(edge)),
            _ => return None,
        };
        let frame = self.model.as_ref()?.windows.iter().find(|w| w.id == id)?.frame;
        self.held = Some(Held { window: id, edge, from: at, frame, hand: at, let_go: None });
        None
    }

    fn release(&mut self, now: Instant) -> bool {
        match &mut self.held {
            Some(h) if h.let_go.is_none() => {
                h.let_go = Some(now);
                false
            }
            _ => false,
        }
    }

    fn drag(&mut self, dragged: Option<(WindowId, (f32, f32))>) {
        // The server drags it: its frames and this side's pointer say where.
        if dragged.is_some() && self.held.is_some_and(|h| h.edge.is_none() && Some(h.window) == dragged.map(|(w, _)| w)) {
            self.held = None;
        }
        self.dragged = dragged;
    }

    fn told_motion(&mut self, motion: bool) {
        self.motion = motion;
    }

    fn masks(&self) -> Vec<(SurfaceId, nova_shell_live::windows::tab_reveal::Cut)> {
        LocalWindows::masks(self)
    }

    fn places(&self) -> Vec<Place> {
        self.posed.iter().flat_map(|(_, p)| p.iter().copied()).chain(self.unseen.iter().copied()).collect()
    }

    fn pixels(&mut self, have: &[SurfaceId], now: Instant) {
        self.have = Some(have.to_vec());
        // A morphing window's app drew its new size: both its textures are
        // here, the old one kept apart. That fades in over the old.
        for (id, to) in self.poses.waiting() {
            let rest = self.model.iter().flat_map(|m| &m.windows).find(|w| w.id == id);
            let Some(root) = rest.and_then(|w| w.surfaces.iter().find(|s| s.root)) else { continue };
            if have.contains(&root.surface) && have.contains(&old_size(root.surface)) {
                let new = content_shot(rest, (to.w, to.h), Picture::New);
                self.poses.arrived(id, new, self.motion);
            }
        }
        for (id, icon, since) in std::mem::take(&mut self.waiting) {
            self.restored(id, icon, since, now);
        }
    }

    fn swipe(&mut self, swipe: Swipe, at: Duration, screen: &str) -> Option<Input> {
        LocalWindows::swipe(self, swipe, at, screen)
    }

    fn bare(&self, at: (f32, f32)) -> bool {
        LocalWindows::bare(self, at)
    }

    fn over(&self) -> Vec<Prim> {
        LocalWindows::over(self)
    }

    fn beside(&self) -> Vec<SurfaceId> {
        let Some(desks) = self.model.as_ref().map(|m| &m.desks) else { return Vec::new() };
        let next = |d: usize| d.abs_diff(desks.shown) == 1;
        let windows = desks.others.iter().filter(|(d, _)| next(*d)).flat_map(|(_, w)| w);
        windows.flat_map(|w| w.surfaces.iter().map(|s| s.surface)).collect()
    }

    #[cfg(test)]
    fn laid(&self) -> &Scene {
        &self.laid
    }
}

#[cfg(test)]
mod tests;
