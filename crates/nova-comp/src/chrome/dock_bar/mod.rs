// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dock and the top bar as Settings → Стол и Док and `nova-ctl dock`
//! / `bar` set them: the modes kept in `settings.json` ([`mode`]), the
//! hidden dock coming out at the bottom edge ([`peek`]), both sliding and
//! fading on the frame clock (`nova_shell_live::shift`), the icons growing under the
//! pointer ([`magnify`]), where all of it is on its way ([`DockBar`], a
//! closed type: the glue here reads the settings, the monitors and the
//! last scene and hands it plain values), and the work area that takes the
//! dock's room while it hides. At rest nothing here wakes the loop: only a pointer
//! move, the one deadline of a dock about to hide, or a motion.

mod bar;
mod magnify;
mod mode;
mod peek;

pub use bar::DockBar;
pub use mode::{BarMode, DockMode};

use crate::frame::clock::Redraw;
use crate::{frame::clock::Motion, state::NovaState};
use nova_shell_ui::DockLens;
use smithay::utils::{Logical, Point};
use std::time::Instant;

/// How this shows on a Remote Navision client ([`crate::backend::remote::registry`]):
/// the top bar drawing in to its clock and back is the client's, by the shell's `Shift` and `shift::BAR`.
pub(crate) const ON_CLIENT: crate::backend::remote::registry::OnClient = crate::backend::remote::registry::OnClient::Shared { flag: "bar_shift" };

/// How the dock's icons grow (Settings → Стол и Док → «Увеличение»): on or
/// off, and the slider's place, 0 to 1 ([`nova_shell_ui::magnify_peak`]).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Magnification {
    pub on: bool,
    pub size: f32,
}

/// On, half as big again: macOS ships it off, but a dock that answers the
/// pointer is what NovaOS wants to feel like out of the box.
impl Default for Magnification {
    fn default() -> Self {
        Self { on: true, size: nova_shell_ui::MAGNIFY_SIZE }
    }
}

impl NovaState {
    /// The dock's mode, kept: windows take or leave its room, and it
    /// slides to where the mode puts it.
    pub fn set_dock(&mut self, mode: DockMode) {
        if self.settings.dock() == mode {
            return;
        }
        tracing::info!(?mode, "dock mode changed");
        self.settings.set_dock(mode);
        self.settings.save();
        self.shell.dock_bar_mut().hide_peek();
        self.dock_follow(Instant::now());
        let fx = self.wm.set_dock_room(mode.keeps_room(), &self.shell.theme().shell);
        self.run_effects(fx);
        self.frame.redraw(Redraw::Dock);
    }

    /// The top bar's mode, kept: its pills draw in or out.
    pub fn set_bar(&mut self, mode: BarMode) {
        if self.settings.bar() == mode {
            return;
        }
        tracing::info!(?mode, "top bar mode changed");
        self.settings.set_bar(mode);
        self.settings.save();
        let draws = self.remote_draws();
        let client = draws.bar && draws.bar_shift;
        shift_bar(self.shell.dock_bar_mut(), mode == BarMode::Min, Instant::now(), self.settings.motion(), client);
        self.frame.redraw(Redraw::Dock);
    }

    /// The pointer moved to `pos`: with «Автоскрытие» the dock comes out at
    /// the bottom edge of its screen and goes once the pointer left it.
    /// Not while the desktop is locked or a fullscreen window covers the
    /// bars there: nothing would show.
    pub fn dock_pointer(&mut self, pos: Point<f64, Logical>) {
        self.magnify_pointer(pos, Instant::now());
        if self.dock_mode() != DockMode::Auto {
            return;
        }
        let Some(head) = self.wm.heads().iter().find(|h| h.dock) else { return };
        let band = self.shell.theme().shell.work_area_bottom;
        let on = self.wm.head_at(pos).is_some_and(|h| h.id == head.id);
        let above = on.then_some(((head.zone.y + head.zone.h) as f64 - pos.y) as f32);
        // Near the bottom only, ask whether anything there would show.
        let covered = |id| self.lock.hides_desktop() || self.wm.desktop().output_placements(id).iter().any(|p| p.fullscreen && p.focused);
        let above = above.filter(|&a| a >= band || !covered(head.id));
        if self.shell.dock_bar_mut().pointer(above, band, Instant::now()) {
            self.dock_follow(Instant::now());
        }
    }

    /// The pointer at `pos` magnifies the dock while it is over it
    /// ([`nova_shell_ui::Scene::dock`] of the last frame there), as
    /// «Увеличение» is set; a change shows on the dock's output only.
    fn magnify_pointer(&mut self, pos: Point<f64, Logical>, now: Instant) {
        let on = self.settings.magnify().on && !self.client_draws_dock();
        let over = self.dock_output().filter(|_| on).and_then(|output| {
            let screen = self.wm.screen(output);
            let (x, y) = (pos.x as f32 - screen.x, pos.y as f32 - screen.y);
            let zone = self.shell.scene(output)?.dock?;
            (x >= zone.x && x < zone.x + zone.w && y >= zone.y && y < zone.y + zone.h).then_some(x)
        });
        if self.shell.dock_bar_mut().magnify(over, now, self.settings.motion()) {
            self.dock_changed();
        }
    }

    /// The dock's mode now: as kept, but one always there hides like
    /// «Автоскрытие» while its output shows a desktop a window has of its
    /// own («Мониторинг»): the window covers the dock's room there.
    fn dock_mode(&self) -> DockMode {
        let mode = self.settings.dock();
        let own = self.dock_output().is_some_and(|o| self.wm.desktop().shows_own_desk(o));
        if mode == DockMode::Always && own {
            DockMode::Auto
        } else {
            mode
        }
    }

    /// The output that draws the dock.
    fn dock_output(&self) -> Option<nova_core::OutputId> {
        match self.wm.heads() {
            [only] => Some(only.id),
            heads => heads.iter().find(|h| h.dock).map(|h| h.id),
        }
    }

    /// Only the dock changed: its output builds its scene again.
    fn dock_changed(&mut self) {
        match self.dock_output() {
            Some(output) => self.frame.scene_changed_on(output),
            None => self.frame.redraw(Redraw::Dock),
        }
    }

    /// What the dock's icons grow by now: off without «Увеличение» or
    /// with less motion, where the hovered icon lifts as before.
    pub fn dock_lens(&self) -> DockLens {
        let peak = if self.client_draws_dock() { 1.0 } else { self.magnify_peak() };
        self.shell.dock_bar().lens(peak)
    }

    /// How many times its size the icon under the pointer grows, as
    /// «Увеличение» and «Меньше движения» say; 1: not at all.
    pub fn magnify_peak(&self) -> f32 {
        let m = self.settings.magnify();
        if m.on && self.settings.motion() {
            nova_shell_ui::magnify_peak(m.size)
        } else {
            1.0
        }
    }

    /// A Remote Navision client grows the dock itself, under its own
    /// pointer ([`crate::backend::Backend::client_draws_dock`]).
    fn client_draws_dock(&self) -> bool {
        self.backend.as_ref().is_some_and(|b| b.client_draws_dock())
    }

    /// «Увеличение» turned on or off, or its slider moved (`size`): the
    /// dock shows it at once; the slider is saved when let go.
    pub(crate) fn set_magnify(&mut self, on: Option<bool>, size: Option<f32>) {
        if let Some(on) = on {
            self.settings.magnify_mut().on = on;
            self.settings.save();
            tracing::info!(on, "dock magnification changed");
        }
        if let Some(size) = size {
            self.settings.magnify_mut().size = size.clamp(0.0, 1.0);
        }
        let pos = self.input.pointer_pos();
        self.magnify_pointer(pos, Instant::now());
        self.frame.redraw(Redraw::Dock);
    }

    /// The dock heads where its mode and the pointer put it; the open
    /// command bar tucks it away (the kit's `.dock.tuck`).
    pub(crate) fn dock_follow(&mut self, now: Instant) {
        let (mode, open, motion) = (self.dock_mode(), self.shell.command().is_open(), self.settings.motion());
        self.shell.dock_bar_mut().follow(mode, open, now, motion);
        // A client that draws the dock slides it on its own clock: ours is
        // where it goes at once, and its model changes once, not each frame.
        if self.client_draws_dock() {
            self.shell.dock_bar_mut().settle_dock();
        }
        self.frame.redraw(Redraw::Dock);
    }

    /// After dispatch: a dock whose pointer left long enough goes, and the
    /// dock and the bar move to `now`, a frame per vblank while they do.
    pub fn dock_bar_tick(&mut self, now: Instant) {
        if self.shell.dock_bar_mut().peek_tick(now) {
            self.dock_follow(now);
        }
        let (dock, bar) = self.shell.dock_bar_mut().move_to(now);
        let at = self.dock_where();
        self.frame.animate_on(Motion::Dock, at, dock);
        self.frame.animate(Motion::Bar, bar);
    }

    /// When the dock that is out goes, waking the loop.
    pub fn dock_bar_next(&self) -> Option<Instant> {
        self.shell.dock_bar().deadline()
    }
}

/// The top bar heads in (`min`) or out. A Remote Navision client that
/// draws it in itself (`client`: it asks for `Draws::bar_shift`) moves it
/// on its own clock: ours is where it goes at once, and its model changes
/// once, not each frame.
pub(crate) fn shift_bar(bars: &mut DockBar, min: bool, now: Instant, motion: bool, client: bool) {
    bars.set_bar(min, now, motion);
    if client {
        bars.settle_bar();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_shell_ui::Away;
    use std::time::Duration;

    // T28 (inventory 5): the top bar drawing in to its clock and back is
    // the client's, by the shell's `Shift` and `shift::BAR`.

    #[test]
    fn the_bar_draws_in_on_the_client_by_bar_shift() {
        use crate::backend::remote::registry::OnClient;
        assert_eq!(ON_CLIENT, OnClient::Shared { flag: "bar_shift" });
    }

    #[test]
    fn settle_bar_with_client() {
        let t = Instant::now();
        for motion in [true, false] {
            let mut bars = DockBar::new(false, false);
            shift_bar(&mut bars, true, t, motion, true);
            assert_eq!(bars.bar_away(), Away::GONE, "motion {motion}: the client draws it in; here it is in at once");
            assert_eq!(bars.move_to(t + Duration::from_millis(16)), (false, false), "motion {motion}: no frames of it to send");
            shift_bar(&mut bars, false, t + Duration::from_millis(32), motion, true);
            assert_eq!(bars.bar_away(), Away::HOME, "motion {motion}: and out again at once");
            assert_eq!(bars.move_to(t + Duration::from_millis(48)), (false, false));
        }
    }

    #[test]
    fn without_a_client_drawing_it_in_the_bar_moves_here() {
        let t = Instant::now();
        let mut bars = DockBar::new(false, false);
        shift_bar(&mut bars, true, t, true, false);
        assert!(bars.move_to(t + Duration::from_millis(16)).1, "it draws in on our frames");
        let mut now = t;
        let rest = (0..200).find(|_| {
            now += Duration::from_millis(16);
            !bars.move_to(now).1
        });
        assert!(rest.is_some(), "and comes to rest");
        assert_eq!(bars.bar_away(), Away::GONE);
    }
}
