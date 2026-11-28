// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Windows coming, going and taking focus as NovaOS shows them, on the
//! frame clock: when each moves is `nova_shell_live::windows`'s (pure, the
//! same a Remote Navision client steps); here a window that
//! closes is drawn once into a picture on the backend's renderer (its
//! surfaces are gone by the next frame), and the pictures live as long as
//! they fade. A client that simply quits when asked to close takes its
//! surfaces with it before its window goes, so a window NovaOS asks to
//! close is drawn at once, and that picture fades if it goes within
//! [`ASKED`]. Windows a layout moves glide to their places; those it gives
//! another size, or that are maximized or made fullscreen, morph to their
//! new frames as pictures. The first window of an app started from the
//! dock comes in out of its icon ([`launched`]).
//! How the poses are drawn is `crate::render`'s.

pub use nova_shell_live::windows::Pose;

mod launched;

use crate::render::{Framed, Picture};
use crate::{
    frame::clock::{Motion, Where},
    state::NovaState,
};
use nova_core::{Command, Placement, Rect, WindowId};
use nova_shell_live::windows::{Origin, Poses, Shot, Start};
use std::time::{Duration, Instant};

/// How long a picture taken as NovaOS asked a window to close waits for
/// it to go: past that the app has asked something back, and when it
/// does go it is drawn as it is then.
const ASKED: Duration = Duration::from_secs(2);

/// A closed window's picture and where it was.
struct Closed {
    framed: Framed,
    picture: Picture,
}

/// A window drawn as NovaOS asked it to close.
struct Asked {
    id: WindowId,
    at: Instant,
    framed: Framed,
    picture: Picture,
}

#[derive(Default)]
pub struct WindowMotion {
    poses: Poses<Picture, Closed>,
    asked: Vec<Asked>,
    launches: launched::Launches,
}

impl WindowMotion {
    /// The renderer was made anew after a GPU reset: the pictures of the
    /// windows in motion were drawn on the old one, so the motions end
    /// where they were going (a recording of starts goes on).
    pub fn let_go_pictures(&mut self) {
        self.poses.let_go_pictures();
        self.asked.clear();
    }

    /// How window `id` is drawn.
    pub fn pose(&self, id: WindowId) -> Pose {
        self.poses.pose(id)
    }

    /// Keep the motions that start a while, for a Remote Navision client
    /// that poses the windows itself, or stop.
    pub fn record(&mut self, on: bool) {
        self.poses.record(on);
    }

    /// The motions that started lately, each with when ([`Poses::timed_starts`]).
    pub fn timed_starts(&self, now: Instant) -> impl Iterator<Item = (u64, Instant, &Start)> {
        self.poses.timed_starts(now)
    }

    /// `entry` was started from the dock at `at` with `token`, after window
    /// `after`: its first window comes out of its icon.
    pub fn launched(&mut self, entry: nova_apps::DockEntry, after: WindowId, token: &str, at: Instant) {
        self.launches.started(entry, after, token, at);
    }

    /// The start with `token` ended without a new window.
    pub fn launch_over(&mut self, token: &str) {
        self.launches.over(token);
    }

    /// Whether window `id` came in already (or is gone).
    pub fn knows(&self, id: WindowId) -> bool {
        self.poses.knows(id)
    }

    /// A motion timed elsewhere started ([`Poses::note`]).
    pub fn note(&mut self, start: Start) {
        self.poses.note(start);
    }

    /// Whether window `id` has shown content where someone sees it or not.
    pub fn shown_before(&self, id: WindowId) -> bool {
        self.poses.knows(id)
    }

    /// Windows move or change: come in, go, glide, light up or dim.
    pub fn moving(&self) -> bool {
        self.poses.moving()
    }

    /// A window comes in, or a closed one's picture goes: what changes
    /// under glass is how big, where and how opaque a window is drawn,
    /// not which windows are there ([`crate::render`] holds the glass over
    /// them meanwhile).
    pub fn posing(&self) -> bool {
        self.poses.posing()
    }

    /// A frame lights up or goes dim by focus: what changes under glass is
    /// how windows look, not where they are ([`crate::render`] holds the
    /// glass over them meanwhile).
    pub fn lighting(&self) -> bool {
        self.poses.lighting()
    }

    /// How lit window `id`'s frame is by focus, 0 to 1; `focused` is where it goes.
    pub fn lit(&self, id: WindowId, focused: bool) -> f32 {
        self.poses.lit(id, focused)
    }

    /// The closed windows still fading, bottom to top: each placed for its
    /// picture ([`Framed`]) and posed.
    pub fn closed(&self) -> impl Iterator<Item = (&Framed, Pose)> {
        self.poses.closed().map(|(c, pose)| (&c.framed, pose))
    }

    /// The picture of closed window `id`.
    pub fn picture(&self, id: WindowId) -> Option<&Picture> {
        self.poses.closing().filter(|c| c.framed.info.id == id).last().map(|c| &c.picture)
    }

    /// The frame window `id` is drawn at while it morphs to a new size:
    /// it is drawn as pictures then ([`Self::morph_pictures`]).
    pub fn morphing(&self, id: WindowId) -> Option<Rect> {
        self.poses.morphing(id)
    }

    /// The pictures morphing window `id` is drawn as with its frame drawn
    /// at `frame`, bottom first, each where it goes and how opaque.
    pub fn morph_pictures(&self, id: WindowId, frame: Rect) -> Vec<(&Picture, Rect, f32)> {
        self.poses.morph_pictures(id, frame)
    }
}

/// Whether `cmd` may move windows other than by the user's hand: those it
/// moves glide. A drag follows the pointer, and a client's own request
/// goes where it asked.
pub fn glides(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::ToggleTiling
            | Command::SetLayout(_)
            | Command::CycleLayout
            | Command::AdjustLayout(_)
            | Command::SwapMaster(_)
            | Command::Minimize(_)
            | Command::Focus(_)
            | Command::MoveToWorkspace { .. }
            | Command::MoveToOutput { .. }
            | Command::SetWorkArea { .. }
            | Command::ToggleMaximize(_)
            | Command::ToggleFullscreen(_)
    )
}

impl NovaState {
    /// Run `f`: the windows it moves (a layout, a window coming or going
    /// on a tiled desktop) glide from where they were drawn, and those it
    /// gives another size (maximized, a new tile) morph from it.
    pub(crate) fn gliding<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let before = self.shown_placements();
        let out = f(self);
        let after: Vec<(WindowId, Rect)> = self.shown_placements().into_iter().map(|p| (p.id, p.frame)).collect();
        let motion = self.settings.motion();
        let mut moving = false;
        for &(id, to) in &after {
            let Some(was) = before.iter().find(|p| p.id == id) else { continue };
            let m = &self.window_motion.poses;
            if !m.morphs(id) && !Poses::<Picture, Closed>::resized(was.frame, to) {
                continue;
            }
            let from = m.drawn_frame(id, was.frame);
            // Its app still shows the old size: drawn now as it was.
            let old = if motion && !m.morphs(id) { self.window_shot(was) } else { None };
            moving |= self.window_motion.poses.morph(id, from, to, old, motion);
        }
        let before: Vec<(WindowId, Rect)> = before.iter().map(|p| (p.id, p.frame)).collect();
        moving |= self.window_motion.poses.relaid(&before, &after, motion);
        if moving {
            let at = self.window_motion_where();
            self.frame.animate_on(Motion::Window, at, true);
        }
        out
    }

    /// The windows someone sees, dialogs aside (they go with theirs).
    fn shown_placements(&self) -> Vec<Placement> {
        self.wm.desktop().placements().into_iter().filter(|p| p.parent.is_none()).collect()
    }

    /// NovaOS asks window `id` to close: where someone sees it, it is
    /// drawn now, for its going if its app quits with it.
    pub(crate) fn window_close_asked(&mut self, id: WindowId) {
        let Some((framed, picture)) = self.window_picture(id) else { return };
        let m = &mut self.window_motion;
        m.asked.retain(|a| a.id != id);
        m.asked.push(Asked { id, at: Instant::now(), framed, picture });
    }

    /// Window `id` is about to go (its toplevel or X11 window was
    /// destroyed): where someone sees it, it fades out as it was drawn
    /// when NovaOS asked it to close, or as it is now.
    pub(crate) fn window_closing(&mut self, id: WindowId) {
        let now = Instant::now();
        let asked = self.window_motion.asked.iter().position(|a| a.id == id && now.saturating_duration_since(a.at) < ASKED);
        let shot = match asked {
            Some(i) => {
                let a = self.window_motion.asked.swap_remove(i);
                Some((a.framed, a.picture))
            }
            None => self.window_picture(id),
        };
        let Some((framed, picture)) = shot else { return };
        self.ui_sound(nova_sound::Sound::Close, 0);
        let motion = self.settings.motion();
        self.window_motion.poses.close(id, Closed { framed, picture }, motion);
        let at = self.window_motion_where();
        self.frame.animate_on(Motion::Window, at, true);
    }

    /// Window `id` drawn now, as the screen shows it, alone with its frame
    /// and shadow; `None` where nobody sees it or it shows nothing.
    fn window_picture(&mut self, id: WindowId) -> Option<(Framed, Picture)> {
        let p = self.wm.desktop().placements().into_iter().find(|p| p.id == id)?;
        self.window_picture_at(&p)
    }

    /// Window `p.id` drawn now as `p` places it, its app's content as it
    /// is; see [`Self::window_picture`].
    fn window_picture_at(&mut self, p: &Placement) -> Option<(Framed, Picture)> {
        let id = p.id;
        if !self.wm.window(id).is_some_and(crate::xwayland::drawn) {
            return None;
        }
        let mut framed = crate::render::framed_at(self, id, p, true)?;
        framed.info.focused = p.focused;
        framed.info.lit = self.window_motion.lit(id, p.focused);
        let output = self.wm.desktop().window(id)?.output;
        let backend = self.backend.clone()?;
        let mut picture = None;
        backend.offscreen(output, &mut |renderer, chrome, scale| match crate::render::picture(renderer, chrome, self, &framed, scale) {
            Ok(p) => picture = Some(p),
            Err(err) => tracing::warn!(%err, "no picture of a closing window"),
        });
        Some((framed, picture?))
    }

    /// Window `p.id` drawn now as `p` places it, for a morph.
    fn window_shot(&mut self, p: &Placement) -> Option<Shot<Picture>> {
        let (framed, picture) = self.window_picture_at(p)?;
        let f = framed.info.frame;
        Some(Shot { picture, frame: (f.w, f.h), margins: [f.x, f.y, framed.size.0 - f.x - f.w, framed.size.1 - f.y - f.h] })
    }

    /// Whether window `id`'s app has drawn the size of its frame `frame`.
    fn drew_size(&self, id: WindowId, framed: bool, frame: Rect) -> bool {
        let Some(w) = self.wm.window(id) else { return false };
        let size = w.geometry().size;
        let (fw, fh) = crate::windows::decor::frame_size((size.w, size.h), self.wm.decor(id, framed));
        (fw - frame.w).abs() < 0.5 && (fh - frame.h).abs() < 0.5
    }

    /// Windows morphing whose apps drew their new sizes: a picture of
    /// each as it is now fades in over its old one.
    fn morphs_arrive(&mut self) {
        let motion = self.settings.motion();
        for (id, to) in self.window_motion.poses.waiting() {
            let Some(p) = self.wm.desktop().placements().into_iter().find(|p| p.id == id) else { continue };
            if (p.frame.w - to.w).abs() >= 0.5 || (p.frame.h - to.h).abs() >= 0.5 || !self.drew_size(id, p.framed, p.frame) {
                continue;
            }
            if let Some(shot) = self.window_shot(&p) {
                self.window_motion.poses.arrived(id, shot, motion);
            }
        }
    }

    /// After dispatch: windows that showed their first content where
    /// someone sees it come in, focus moves the lit frame, closed windows
    /// fade. With every window known, focus where it was and nothing
    /// moving, this costs a look at each window's id.
    pub fn window_motion_tick(&mut self, now: Instant) {
        let motion = self.settings.motion();
        let fresh: Vec<WindowId> = self
            .wm
            .windows()
            .filter(|(id, w)| !self.window_motion.poses.knows(*id) && crate::xwayland::drawn(w))
            .map(|(id, _)| id)
            .collect();
        if !fresh.is_empty() {
            let shown = self.wm.desktop().placements();
            let mut came = false;
            for id in fresh {
                let seen = shown.iter().find(|p| p.id == id);
                // The first window of an app started from the dock, not
                // its dialog, flies out of the app's icon.
                let launched = seen.filter(|p| p.parent.is_none() && self.window_motion.launches.take(id, self.wm.app_id(id), now));
                let from = launched.map(|p| Origin::of(self.dock_icon(id), p.frame));
                // A window, not its dialog, comes in where someone sees it.
                came |= self.window_motion.poses.mapped(id, seen.is_some(), from, motion) && seen.is_some_and(|p| p.parent.is_none());
            }
            if came {
                self.ui_sound(nova_sound::Sound::Open, 0);
            }
        }
        let wm = &self.wm;
        let m = &mut self.window_motion;
        m.asked.retain(|a| now.saturating_duration_since(a.at) < ASKED && wm.window(a.id).is_some());
        m.poses.forget(|id| wm.window(id).is_some());
        let d = self.wm.desktop();
        // A tab shown in its frame's place takes the frame's light as it is.
        m.poses.focus(d.focused(), |was, now| d.tabs(now).is_some_and(|(ids, _)| ids.contains(&was)), motion);
        if !m.poses.waiting().is_empty() {
            self.morphs_arrive();
        }
        let Some(stepped) = self.window_motion.poses.step(now) else {
            // Nothing of the windows moves: the frame clock must not go on
            // ticking for them. A motion set going (`gliding`,
            // `window_closing`) that ended before its first step left
            // Window marked moving, and the clock woke the loop every
            // frame with nothing to draw (#1244: «moving [Window]», 0
            // frames and 300 timer wakeups in 5 s on a headless desk).
            if self.frame.moves(Motion::Window) {
                tracing::debug!("the windows rest: their motion stops the frame clock");
                self.frame.animate_on(Motion::Window, Where::On(Vec::new()), false);
            }
            return;
        };
        if stepped.lit {
            // Focus came to rest: the glass held over the frames it lit and
            // dimmed is made again over them as they are now.
            self.frame.redraw(crate::frame::clock::Redraw::Windows);
        }
        let at = self.window_motion_where();
        self.frame.animate_on(Motion::Window, at, stepped.moving);
    }

    /// The outputs whose scene the windows' motion changes: those that draw
    /// a gliding window anywhere between where it is drawn now and its
    /// frame, a window coming in or lighting up, or a closed one's
    /// picture fading — each with its shadow. A glide on one monitor wakes
    /// no other.
    fn window_motion_where(&self) -> Where {
        let m = &self.window_motion.poses;
        let [left, top, right, bottom] = nova_shell_ui::shadow_reach(self.shell.theme(), self.shell.mode());
        let shadowed = |r: Rect| Rect::new(r.x - left, r.y - top, r.w + left + right, r.h + top + bottom);
        let mut areas: Vec<Rect> = m.closing().map(|c| Rect::new(c.framed.origin.0 as f32, c.framed.origin.1 as f32, c.framed.size.0, c.framed.size.1)).collect();
        areas.extend(m.morph_areas().map(shadowed));
        let shifts: Vec<(WindowId, (f32, f32))> = m.shifts().collect();
        if !shifts.is_empty() {
            for p in self.wm.desktop().placements() {
                // A dialog goes with its window.
                let Some((_, (dx, dy))) = shifts.iter().find(|(id, _)| *id == p.id || Some(*id) == p.parent) else { continue };
                let f = p.frame;
                let (x0, y0) = (f.x.min(f.x + dx), f.y.min(f.y + dy));
                areas.push(shadowed(Rect::new(x0, y0, f.w + dx.abs(), f.h + dy.abs())));
            }
        }
        let single = self.wm.heads().len() <= 1;
        let overlaps = |a: &Rect, b: Rect| a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
        Where::On(self.wm.heads().iter().map(|h| h.id).filter(|&o| single || areas.iter().any(|a| overlaps(a, self.wm.screen(o)))).collect())
    }
}
