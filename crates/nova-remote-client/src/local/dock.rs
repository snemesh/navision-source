// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dock, drawn by the client: what it shows comes from the server
//! ([`DockModel`], in the server's [`Look`]), how it moves is this side's —
//! the icons near the pointer grow (`nova_shell_ui`'s magnification, on
//! the compositor's own [`Magnify`]), the icon under the pointer
//! shows its name, a starting app hops on this clock, and the dock slides
//! away and back on the compositor's own spring (`nova_shell_live::shift`):
//! the server says only where it rests. It is laid out with
//! the shell's own code ([`nova_shell_ui::build_dock`]), so it looks as the
//! server's would, to the pixel.
//!
//! The server keeps its own dock at rest, where its clicks land; a click
//! on a grown icon goes to the server at the middle of that icon at rest
//! ([`LocalDock::click`]). At rest nothing here asks for a frame.

use nova_apps::DockEntry;
use nova_core::WindowId;
use nova_paint::{Bitmap, Measure, Prim};
use nova_remote_protocol::scene::local::{DockModel, Look};
use nova_remote_protocol::scene::BitmapRef;
use nova_shell_live::magnify::Magnify;
use nova_shell_live::shift::{self, Shift};
use nova_shell_ui::{build_dock, AppLook, DockLens, Hit, Scene, ShellInput, WinInfo};
use nova_theme::Color;
use std::time::Instant;

/// What gives the picture of a hash the client has (`Bitmaps::get`).
pub type BitmapOf<'a> = dyn FnMut(&BitmapRef) -> Option<Bitmap> + 'a;

/// The dock as this side has it.
#[derive(Debug)]
pub struct LocalDock {
    model: Option<DockModel>,
    /// When the model came: its apps have hopped since, on this clock.
    came: Instant,
    look: Option<Look>,
    /// How far it is magnified, and where along it.
    magnify: Magnify,
    /// The pointer on the screen; none off the window.
    pointer: Option<(f32, f32)>,
    /// The last layout: where the pointer magnifies and hovers it.
    laid: Scene,
    /// On its way away or back, where the server's dock rests.
    away: Shift,
}

impl Default for LocalDock {
    fn default() -> Self {
        Self {
            model: None,
            came: Instant::now(),
            look: None,
            magnify: Magnify::default(),
            pointer: None,
            laid: Scene::default(),
            away: Shift::new(false),
        }
    }
}

impl LocalDock {
    /// What the dock shows now, as of `now`.
    pub fn model(&mut self, model: DockModel, now: Instant) {
        // The server's dock rests where it goes; this one slides there,
        // unless it is the first word on it.
        let gone = model.away.0 >= 0.5;
        if self.model.is_none() {
            self.away = Shift::new(gone);
        } else {
            let motion = self.look.as_ref().is_none_or(|l| l.motion);
            self.away.set(gone, &shift::DOCK, now, motion);
        }
        self.model = Some(model);
        self.came = now;
    }

    pub fn look(&mut self, look: Look) {
        self.look = Some(look);
    }

    /// The accent the parts have now, eased as theirs (`Drawing`'s
    /// recolor): the dock wears the same one, not the one it goes to.
    pub fn accent(&mut self, chosen: [Color; 2]) {
        if let Some(look) = &mut self.look {
            look.theme.accent.chosen = chosen;
        }
    }

    /// Whether the dock, as last laid out, is at `at`.
    pub fn over(&self, at: (f32, f32)) -> bool {
        self.laid.dock.is_some_and(|z| inside(z, at)) || self.laid.top_hit(at.0, at.1).is_some()
    }

    /// A new connection: nothing until the server says again.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The pointer is at `at` on the screen (`None`: off the window).
    /// Returns whether the dock looks different now.
    pub fn pointer(&mut self, at: Option<(f32, f32)>, now: Instant) -> bool {
        let hovered = |d: &Self| d.pointer.and_then(|(x, y)| d.laid.top_hit(x, y).cloned());
        let before = hovered(self);
        self.pointer = at;
        let peak = self.peak();
        let motion = peak > 1.0;
        let over = at.filter(|_| motion).filter(|&(x, y)| self.laid.dock.is_some_and(|z| x >= z.x && x < z.x + z.w && y >= z.y && y < z.y + z.h));
        let grown = self.magnify.point(over.map(|(x, _)| x), now, motion);
        hovered(self) != before || grown
    }

    /// Move to `now`. Returns whether it still moves: the amount on its
    /// spring, the dock sliding, or an app hopping.
    pub fn tick(&mut self, now: Instant) -> bool {
        let sliding = self.away.tick(now);
        let magnifying = self.magnify.tick(now);
        sliding || magnifying || self.model.as_ref().is_some_and(|m| !m.starting.is_empty())
    }

    /// The dock's prims, laid out for `now`; `bitmap_of` gives an icon the
    /// client has. Nothing before the server said what it shows.
    pub fn build(&mut self, m: &mut dyn Measure, bitmap_of: &mut BitmapOf, now: Instant) -> &[Prim] {
        let lens = self.magnify.lens(self.peak());
        let hover = self.pointer.and_then(|(x, y)| self.laid.top_hit(x, y).cloned());
        self.laid = self.lay(lens, hover.as_ref(), m, bitmap_of, now).unwrap_or_default();
        &self.laid.prims
    }

    /// Where a press at `at` should land on the server, whose dock stays
    /// at rest: on a grown icon, the middle of that icon at rest; between
    /// grown icons, between the same two at rest (never on an icon the
    /// grown dock had moved away). `None` when it lands where it is: off
    /// the dock, or nothing grown.
    pub fn click(&self, at: (f32, f32), m: &mut dyn Measure, bitmap_of: &mut BitmapOf, now: Instant) -> Option<(f32, f32)> {
        let lens = self.magnify.lens(self.peak());
        if lens.amount <= 0.0 || !self.laid.dock.is_some_and(|z| inside(z, at)) {
            return None;
        }
        let rest = self.lay(DockLens { amount: 0.0, ..lens }, None, m, bitmap_of, now)?;
        let icons = |s: &Scene| {
            let mut icons: Vec<nova_anim::RectF> = s.hits.iter().map(|h| h.rect).collect();
            icons.sort_by(|a, b| a.x.total_cmp(&b.x));
            icons
        };
        let (grown, still, zone) = (icons(&self.laid), icons(&rest), rest.dock?);
        if grown.len() != still.len() {
            return None;
        }
        if let Some(k) = grown.iter().position(|r| inside(*r, at)) {
            let r = still[k];
            return Some((r.x + r.w / 2.0, r.y + r.h / 2.0));
        }
        // Above the dock at rest nothing of it is there: as it is.
        if at.1 < zone.y {
            return None;
        }
        let k = grown.iter().filter(|r| r.x + r.w <= at.0).count();
        let left = if k == 0 { zone.x } else { still[k - 1].x + still[k - 1].w };
        let right = still.get(k).map_or(zone.x + zone.w, |r| r.x);
        Some(((left + right) / 2.0, at.1.min(zone.y + zone.h - 1.0)))
    }

    fn peak(&self) -> f32 {
        self.model.as_ref().map_or(1.0, |m| m.peak)
    }

    fn lay(&self, lens: DockLens, hover: Option<&Hit>, m: &mut dyn Measure, bitmap_of: &mut BitmapOf, now: Instant) -> Option<Scene> {
        let (model, look) = (self.model.as_ref()?, self.look.as_ref()?);
        let windows: Vec<WinInfo> = model.windows.iter().map(|(id, app)| window(*id, app)).collect();
        let minimized: Vec<(WindowId, &str)> = model.minimized.iter().map(|(id, app)| (*id, app.as_str())).collect();
        let elsewhere: Vec<(WindowId, &str)> = model.elsewhere.iter().map(|(id, app)| (*id, app.as_str())).collect();
        let looks: Vec<AppLook> = model
            .looks
            .iter()
            .map(|l| AppLook { app_id: l.app_id.clone(), name: l.name.clone(), icon: l.icon.as_ref().and_then(&mut *bitmap_of) })
            .collect();
        let since = nova_anim::clock::span(now.saturating_duration_since(self.came)).as_secs_f32();
        let starting: Vec<(DockEntry, f32)> = model
            .starting
            .iter()
            .filter_map(|s| DockEntry::ALL.into_iter().find(|e| format!("{e:?}") == s.entry).map(|e| (e, s.secs + since)))
            .collect();
        let size = (model.zone.x + model.zone.w, model.zone.y + model.zone.h);
        let input = ShellInput {
            windows: &windows,
            dock: true,
            dock_away: self.away.away(),
            dock_lens: lens,
            starting: &starting,
            elsewhere: &elsewhere,
            minimized: &minimized,
            looks: &looks,
            toast: model.toast.then_some(("", 1.0)),
            blur: look.blur,
            hover,
            pointer: self.pointer.unwrap_or((0.0, 0.0)),
            ..ShellInput::bare(size, model.zone, &look.theme, look.mode, look.solid)
        };
        Some(build_dock(&input, m))
    }
}

/// A point in a rectangle, as the shell's hits take it.
fn inside(r: nova_anim::RectF, (x, y): (f32, f32)) -> bool {
    x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h
}

/// A window as the dock sees it: its app.
fn window(id: WindowId, app_id: &str) -> WinInfo {
    let none = nova_anim::RectF::new(0.0, 0.0, 0.0, 0.0);
    WinInfo {
        id,
        frame: none,
        title: String::new(),
        app_id: app_id.into(),
        focused: false,
        maximized: false,
        fullscreen: false,
        decorated: false,
        strip: None,
        clear: false,
        shadow: false,
        input: none,
        dialog: false,
        alpha: 1.0,
        shade: 0.0,
        scale: 1.0,
        lit: 0.0,
        picture: false,
        spark: None,
        tabs: Vec::new(),
        tab_drop: None,
    }
}

#[cfg(test)]
mod tests;
