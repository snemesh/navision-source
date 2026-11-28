// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The parts the client draws itself on the one path
//! (`nova_remote_protocol::scene::local::Part`): each is a [`Drawn`] in a
//! file of its own beside this one, made by [`drawer`]. [`Drawing`] keeps
//! them all: it hands each the model the server sent, steps them on this
//! side's clock, lays out those the frame has a slot for, and gives the
//! pointer to the topmost one that takes it (a later slot is drawn over an
//! earlier one), so a menu over the dock keeps the dock from growing under it.

use super::dock::BitmapOf;
use super::bar::LocalBar;
use super::command::LocalCommand;
use super::control::LocalControl;
use super::hud::LocalHud;
use super::lock::LocalLock;
use super::notice::LocalNotice;
use super::orb::LocalOrb;
use super::password::LocalPassword;
use super::shot::LocalShot;
use super::menus::LocalMenus;
use super::toast::LocalToast;
use super::windows::LocalWindows;
use nova_paint::{Measure, Prim};
use nova_remote_protocol::scene::local::{Look, Model, Part, Slot};
use nova_remote_protocol::scene::Place;
use nova_remote_protocol::surface::SurfaceId;
use nova_remote_protocol::Input;
use nova_shell_live::desks::slide::Swipe;
use nova_shell_live::spin::Spin;
use nova_theme::{Color, Recolor};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The agents' ring of a screen: the bar's and the agents' popover's are
/// one, as NovaOS turns one for both (`agent/service`), so they show one angle.
pub type Ring = Rc<Cell<Turn>>;

/// Where the agents' ring of a screen is.
#[derive(Clone, Copy, Debug, Default)]
pub struct Turn {
    pub spin: Spin,
    /// The run of it the server told last (`spin_event`); none told yet.
    pub run: Option<u32>,
    /// The angle the server's popover says it stands at, with less motion.
    pub standing: Option<u16>,
}

/// The server told the ring's run `run`, turned `ms`: the run that turns
/// goes on from where it is, told again it does not jump; a new one turns
/// from its own start.
pub fn told(ring: &Ring, run: u32, ms: u32, now: Instant) {
    let mut t = ring.get();
    if !(t.spin.turning() && t.run == Some(run)) {
        t.spin = Spin::turned_ms(ms, now);
    }
    (t.run, t.standing) = (Some(run), None);
    ring.set(t);
}

/// A part of the shell the client draws itself.
pub trait Drawn: std::fmt::Debug {
    /// What the server says it shows now (only when that changed).
    fn model(&mut self, model: Model, now: Instant);

    /// The agents' ring it turns with the screen's other parts, if it
    /// draws one: told once, as the screen's parts are made.
    fn ring(&mut self, _ring: &Ring) {}

    /// «Меньше движения» is off (`true`), as the look the server sends
    /// says: told with each look, before the next step.
    fn told_motion(&mut self, _motion: bool) {}

    /// The frame has no slot for it any more: what it held for the server
    /// (a press whose release does not come) lets go.
    fn gone(&mut self, _now: Instant) {}

    /// What draws it on another screen of this client, sharing what NovaOS
    /// keeps once for every screen; `None`: a drawer of its own ([`drawer`]).
    fn other_screen(&self) -> Option<Box<dyn Drawn>> {
        None
    }

    /// Its prims at `now`, laid out with the shell's own code in the
    /// server's `look`; empty when it shows nothing.
    fn prims(&mut self, look: &Look, m: &mut dyn Measure, bitmap_of: &mut BitmapOf, now: Instant) -> Vec<Prim>;

    /// How far in the indicator of a key at the screen's top right shows
    /// now, while one does: the parts laid out after it stand under it.
    fn corner(&self) -> Option<f32> {
        None
    }

    /// The parts laid out before it show an indicator `corner` far in
    /// ([`Drawn::corner`]), none if they show none: told before its prims.
    fn under(&mut self, _corner: Option<f32>) {}

    /// Move to `now`. Whether it still moves: frames are due only while
    /// some part's does.
    fn step(&mut self, now: Instant) -> bool;

    /// When it will move again while it rests now (an indicator that fades
    /// after its stay): the client wakes then, and not before.
    fn next(&self, _now: Instant) -> Option<Instant> {
        None
    }

    /// Whether it takes the pointer at `at`: the parts under it and the
    /// dock do not see it there (an open menu's click outside it).
    fn takes_pointer(&self, _at: (f32, f32)) -> bool {
        false
    }

    /// The pointer is at `at` (`None`: not on this part, or off the
    /// window). Whether it looks different now.
    fn pointer(&mut self, _at: Option<(f32, f32)>, _now: Instant) -> bool {
        false
    }

    /// The left button went down at `at`, on this part (a glass button
    /// goes in). Where the press lands on the server, whose part stays at
    /// rest; `None` where it is.
    fn click(&mut self, _at: (f32, f32), _now: Instant) -> Option<(f32, f32)> {
        None
    }

    /// The left button went up. Whether it looks different (a button
    /// springs back).
    fn release(&mut self, _now: Instant) -> bool {
        false
    }

    /// Its last layout, for tests.
    #[cfg(test)]
    fn laid(&self) -> &nova_shell_ui::Scene {
        static NONE: std::sync::OnceLock<nova_shell_ui::Scene> = std::sync::OnceLock::new();
        NONE.get_or_init(nova_shell_ui::Scene::default)
    }

    /// The server drags window `.0`, and this side's pointer is `.1` ahead
    /// of where its frame has it (`super::drag::Trail`); none while it
    /// drags nothing. A part that draws that window carries it along.
    fn drag(&mut self, _dragged: Option<(nova_core::WindowId, (f32, f32))>) {}

    /// Where the pixels of the windows this part poses go now, in place of
    /// the frame's places for the same windows (a window the client
    /// scales, fades or glides carries its pixels with it).
    fn places(&self) -> Vec<Place> {
        Vec::new()
    }

    /// The pictures of [`Drawn::places`] a new tab's circle cuts now, by
    /// their surface (logical points of the screen): the new tab's inside
    /// it, the tab's before outside it (`nova_shell_live::windows::tab_reveal`).
    /// T61: a stub, none yet.
    fn masks(&self) -> Vec<(SurfaceId, nova_shell_live::windows::tab_reveal::Cut)> {
        Vec::new()
    }

    /// The surfaces whose pixels this side has at `now` (a texture with a
    /// commit in it): a part that waits for a window's pixels before it
    /// moves it starts then.
    fn pixels(&mut self, _have: &[SurfaceId], _now: Instant) {}

    /// Two fingers on the Mac's trackpad carry the desktops' strip of
    /// `screen` (`swipe` at the Mac's time `at`): a part that draws the
    /// desktops follows them, and as they lift says where to (`Input::Desk`).
    fn swipe(&mut self, _swipe: Swipe, _at: Duration, _screen: &str) -> Option<Input> {
        None
    }

    /// Nothing of this part is at `at`: the bare desktop, as far as it goes.
    fn bare(&self, _at: (f32, f32)) -> bool {
        true
    }

    /// The surfaces of the windows on the desktops next to the one shown:
    /// the strip brings them in as two fingers carry it.
    fn beside(&self) -> Vec<SurfaceId> {
        Vec::new()
    }

    /// What it drew with its last prims to go over the whole screen, the
    /// Dock and the bar with it (the windows flying into the Dock or out
    /// of it, as NovaOS draws its flights over the scene).
    fn over(&self) -> Vec<Prim> {
        Vec::new()
    }

    /// What the last release of the left button tells the server of this
    /// part on `screen`, once: the screenshot overlay's area let go of
    /// (`Input::ShotArea`).
    fn told(&mut self, _screen: &str) -> Option<Input> {
        None
    }
}

/// Every part this build of the client draws on the one path, in the
/// order they are laid out (the indicator of a key before the parts that
/// stand under it).
pub const ORDER: [Part; 12] = [
    Part::Toast,
    Part::Bar,
    Part::Hud,
    Part::Windows,
    Part::Notice,
    Part::Control,
    Part::Command,
    Part::Shot,
    Part::Password,
    // The orb takes no pointer.
    Part::Orb,
    Part::Lock,
    // Last: the topmost part, which takes the pointer first.
    Part::Menus,
];

/// The parts whose drawer here is only a stub that draws nothing: the
/// server draws them in its frame, and the client does not ask for them
/// (`Draws::ALL`). The task that draws one takes it off this list in the
/// same change that turns its flag on.
pub const NOT_YET: [Part; 0] = [];

/// What draws `part`, before the server said anything of it.
pub fn drawer(part: Part) -> Box<dyn Drawn> {
    match part {
        Part::Toast => Box::<LocalToast>::default(),
        Part::Bar => Box::<LocalBar>::default(),
        Part::Hud => Box::<LocalHud>::default(),
        Part::Windows => Box::<LocalWindows>::default(),
        Part::Notice => Box::<LocalNotice>::default(),
        Part::Control => Box::<LocalControl>::default(),
        Part::Command => Box::<LocalCommand>::default(),
        Part::Menus => Box::<LocalMenus>::default(),
        Part::Shot => Box::<LocalShot>::default(),
        Part::Password => Box::<LocalPassword>::default(),
        Part::Orb => Box::<LocalOrb>::default(),
        Part::Lock => Box::<LocalLock>::default(),
    }
}

/// Where a part goes among those at the same place of a frame, bottom
/// first; the dock is `None`. The order `nova_shell_ui::build` draws them
/// in on NovaOS: the windows, the bar, the dock, the control centre, the
/// command bar, the toast, the indicator of a key, the Помощник's banner,
/// and the menus over them (`Parts::leaving`); the password window, the
/// orb and the lock screen, which are in the shell's scene there, over
/// those; the screenshot overlay, drawn past the scene, over all. The
/// order of the slots in a frame is not taken: an older server sent them
/// as it gathered the parts.
pub fn layer(part: Option<Part>) -> u8 {
    match part {
        Some(Part::Windows) => 0,
        Some(Part::Bar) => 1,
        None => 2,
        Some(Part::Control) => 3,
        Some(Part::Command) => 4,
        Some(Part::Toast) => 5,
        Some(Part::Hud) => 6,
        Some(Part::Notice) => 7,
        Some(Part::Menus) => 8,
        // The orb draws nothing here yet.
        Some(Part::Password) => 9,
        Some(Part::Orb) => 10,
        Some(Part::Lock) => 11,
        Some(Part::Shot) => 12,
    }
}

/// A screen's `parts`, with one agents' ring for those that turn it ([`Ring`]).
fn wired(mut parts: Vec<(Part, Box<dyn Drawn>)>) -> Vec<(Part, Box<dyn Drawn>)> {
    let ring = Ring::default();
    parts.iter_mut().for_each(|(_, d)| d.ring(&ring));
    parts
}

/// The parts of a screen the client draws itself, and the look they take.
#[derive(Debug)]
pub struct Drawing {
    parts: Vec<(Part, Box<dyn Drawn>)>,
    look: Option<Look>,
    /// The parts the last frame has a slot for, bottom first.
    shown: Vec<Part>,
    /// A new accent easing in on this side's clock ([`Look::recolor`]):
    /// the look's accent is where it is now.
    recolor: Option<Recolor>,
    /// A change told with the last look, set off with the next frame: the
    /// accent it goes from and to, and how long ago it started.
    told: Option<([Color; 2], [Color; 2], Duration)>,
    /// The last change told: told again, it does not play again.
    played: Option<u32>,
}

impl Default for Drawing {
    fn default() -> Self {
        Self {
            parts: wired(ORDER.into_iter().map(|part| (part, drawer(part))).collect()),
            look: None,
            shown: Vec::new(),
            recolor: None,
            told: None,
            played: None,
        }
    }
}

impl Drawing {
    /// A frame came: what changed of the parts, and where they go now.
    pub fn frame(&mut self, models: Vec<Model>, slots: &[Slot], now: Instant) {
        for model in models {
            if let Some((_, part)) = self.parts.iter_mut().find(|(p, _)| *p == model.part()) {
                part.model(model, now);
            }
        }
        let mut slots = slots.to_vec();
        slots.sort_by_key(|s| (s.at, layer(Some(s.part))));
        let was = std::mem::replace(&mut self.shown, slots.iter().map(|s| s.part).collect());
        for (_, part) in self.parts.iter_mut().filter(|(p, _)| was.contains(p) && !self.shown.contains(p)) {
            part.gone(now);
        }
        if let Some((from, to, ago)) = self.told.take() {
            // Started `ago` before now; a moment before this clock's start
            // is long over.
            let mut recolor = Recolor::new(from);
            match now.checked_sub(ago) {
                Some(started) => recolor.to(to, started, true),
                None => recolor.to(to, now, false),
            }
            self.recolor = Some(recolor);
            self.recolored();
        }
    }

    /// The look the server sends: a change of accent it tells (a number not
    /// played yet) eases in from the next frame; the same change told
    /// again goes on as it goes.
    pub fn look(&mut self, look: Look) {
        let to = look.theme.accent.chosen;
        match look.recolor.filter(|_| look.motion) {
            Some(change) if self.played == Some(change.event) => {}
            Some(change) => {
                self.played = Some(change.event);
                self.recolor = None;
                self.told = Some((change.from, to, change.ago()));
            }
            None => {
                self.played = look.recolor.map(|c| c.event);
                self.recolor = None;
                self.told = None;
            }
        }
        self.parts.iter_mut().for_each(|(_, d)| d.told_motion(look.motion));
        self.look = Some(look);
        self.recolored();
    }

    /// The look's accent where the change under way is now.
    fn recolored(&mut self) {
        let accent = match (&self.recolor, &self.told) {
            (Some(recolor), _) => recolor.now(),
            (None, Some((from, _, _))) => *from,
            (None, None) => return,
        };
        if let Some(look) = &mut self.look {
            look.theme.accent.chosen = accent;
        }
    }

    pub fn look_now(&self) -> Option<&Look> {
        self.look.as_ref()
    }

    /// The parts of another screen of this client: what NovaOS keeps once
    /// for every screen (the glass buttons pressed in the password window,
    /// `chrome/press.rs`) is the same for both.
    pub fn other_screen(&self) -> Drawing {
        let parts = wired(self.parts.iter().map(|(p, d)| (*p, d.other_screen().unwrap_or_else(|| drawer(*p)))).collect());
        Self { parts, ..Self::default() }
    }

    /// A new connection: nothing until the server says again.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The parts on screen, bottom first.
    pub fn shown(&self) -> &[Part] {
        &self.shown
    }

    /// The prims of each part the frame has a slot for, at `now`.
    pub fn prims(&mut self, m: &mut dyn Measure, bitmap_of: &mut BitmapOf, now: Instant) -> Vec<(Part, Vec<Prim>)> {
        let Some(look) = &self.look else { return Vec::new() };
        let shown = &self.shown;
        let mut corner = None;
        let mut all = Vec::new();
        for (part, drawn) in self.parts.iter_mut().filter(|(p, _)| shown.contains(p)) {
            drawn.under(corner);
            all.push((*part, drawn.prims(look, m, bitmap_of, now)));
            corner = drawn.corner().or(corner);
        }
        all
    }

    /// Move every part and the accent to `now`; whether any shown still moves.
    pub fn step(&mut self, now: Instant) -> bool {
        let recoloring = self.recolor.as_mut().is_some_and(|r| r.tick(now));
        self.recolored();
        if !recoloring {
            self.recolor = None;
        }
        let shown = &self.shown;
        self.parts.iter_mut().filter(|(p, _)| shown.contains(p)).fold(recoloring, |moving, (_, d)| d.step(now) | moving)
    }

    /// The soonest moment a shown part at rest will move again ([`Drawn::next`]).
    pub fn next(&self, now: Instant) -> Option<Instant> {
        self.parts.iter().filter(|(p, _)| self.shown.contains(p)).filter_map(|(_, d)| d.next(now)).min()
    }

    /// The places the shown parts set for their windows' pixels
    /// ([`Drawn::places`]): they stand in for the frame's for those windows.
    pub fn places(&self) -> Vec<Place> {
        self.parts.iter().filter(|(p, _)| self.shown.contains(p)).flat_map(|(_, d)| d.places()).collect()
    }

    /// The cuts of the shown parts' places ([`Drawn::masks`]).
    pub fn masks(&self) -> Vec<(SurfaceId, nova_shell_live::windows::tab_reveal::Cut)> {
        self.parts.iter().filter(|(p, _)| self.shown.contains(p)).flat_map(|(_, d)| d.masks()).collect()
    }

    /// The surfaces whose pixels this side has now ([`Drawn::pixels`]): every part hears it.
    pub fn pixels(&mut self, have: &[SurfaceId], now: Instant) {
        for (_, drawn) in &mut self.parts {
            drawn.pixels(have, now);
        }
    }

    /// The server drags a window this far behind this side's pointer
    /// ([`Drawn::drag`]), or nothing: every part hears it.
    pub fn drag(&mut self, dragged: Option<(nova_core::WindowId, (f32, f32))>) {
        for (_, drawn) in &mut self.parts {
            drawn.drag(dragged);
        }
    }

    /// Two fingers carry the desktops' strip of `screen` ([`Drawn::swipe`]):
    /// the shown part that draws the desktops follows them; what it tells
    /// the server as they lift.
    pub fn swipe(&mut self, swipe: Swipe, at: Duration, screen: &str) -> Option<Input> {
        let shown = &self.shown;
        let mut told = None;
        for (_, drawn) in self.parts.iter_mut().filter(|(p, _)| shown.contains(p)) {
            told = drawn.swipe(swipe, at, screen).or(told);
        }
        told
    }

    /// The left button went up: what the parts tell the server of it on
    /// `screen` ([`Drawn::told`]).
    pub fn let_go(&mut self, screen: &str) -> Option<Input> {
        self.parts.iter_mut().fold(None, |told, (_, d)| d.told(screen).or(told))
    }

    /// No part on screen has anything at `at` ([`Drawn::bare`]): the bare
    /// desktop, as far as the parts drawn here go.
    pub fn bare(&self, at: (f32, f32)) -> bool {
        self.parts.iter().filter(|(p, _)| self.shown.contains(p)).all(|(_, d)| d.bare(at))
    }

    /// The surfaces of the windows the strip brings in from the desktops
    /// next to the shown one ([`Drawn::beside`]).
    pub fn beside(&self) -> Vec<SurfaceId> {
        self.parts.iter().filter(|(p, _)| self.shown.contains(p)).flat_map(|(_, d)| d.beside()).collect()
    }

    /// What the parts on screen drew with their last prims to go over the
    /// whole screen ([`Drawn::over`]), bottom first.
    pub fn over(&self) -> Vec<Prim> {
        self.parts.iter().filter(|(p, _)| self.shown.contains(p)).flat_map(|(_, d)| d.over()).collect()
    }

    /// Whether a part on screen draws `part`.
    pub fn shows(&self, part: Part) -> bool {
        self.shown.contains(&part)
    }

    /// Whether a part on screen takes the pointer at `at`.
    pub fn takes_pointer(&self, at: (f32, f32)) -> bool {
        self.on_top(at).is_some()
    }

    /// The pointer moved to `at`: the topmost part that takes it there
    /// gets it, the rest hear it is not on them. Whether anything looks different.
    pub fn pointer(&mut self, at: Option<(f32, f32)>, now: Instant) -> bool {
        let top = at.and_then(|a| self.on_top(a));
        let mut changed = false;
        for (part, drawn) in &mut self.parts {
            changed |= drawn.pointer(at.filter(|_| top == Some(*part)), now);
        }
        changed
    }

    /// Where a press at `at` lands on the server, if a part moves it.
    pub fn click(&mut self, at: (f32, f32), now: Instant) -> Option<(f32, f32)> {
        let top = self.on_top(at)?;
        self.parts.iter_mut().find(|(p, _)| *p == top).and_then(|(_, d)| d.click(at, now))
    }

    /// The left button went up: every part hears it. Whether anything looks different.
    pub fn release(&mut self, now: Instant) -> bool {
        self.parts.iter_mut().fold(false, |changed, (_, d)| d.release(now) | changed)
    }

    /// The last layout of `part` (tests: where its buttons are).
    #[cfg(test)]
    pub fn parts_laid(&self, part: Part) -> &nova_shell_ui::Scene {
        self.parts.iter().find(|(p, _)| *p == part).map(|(_, d)| d.laid()).expect("a part of this build")
    }

    /// The topmost part on screen that takes the pointer at `at`.
    fn on_top(&self, at: (f32, f32)) -> Option<Part> {
        self.shown.iter().rev().copied().find(|p| self.parts.iter().any(|(q, d)| q == p && d.takes_pointer(at)))
    }
}

#[cfg(test)]
mod tests {
    //! The order of the parts on screen is the scene's on NovaOS
    //! (`nova_shell_ui::build`): the windows, then the bar over them; a
    //! window as big as the screen does not cover the bar.
    use super::*;
    use crate::local::testkit::Mono;
    use nova_anim::RectF;
    use nova_core::WindowId;
    use nova_remote_protocol::scene::local::bar::{Agents, BarModel, Lit};
    use nova_remote_protocol::scene::local::windows::{RestWindow, SurfaceAt, WindowsModel};
    use nova_remote_protocol::surface::SurfaceId;
    use nova_theme::{Mode, Theme};

    const SCREEN: RectF = RectF { x: 0.0, y: 0.0, w: 1280.0, h: 800.0 };

    fn look() -> Look {
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        Look { theme, mode: Mode::Dark, blur: true, solid: false, motion: true, recolor: None }
    }

    fn bar() -> Model {
        Model::Bar(Box::new(BarModel {
            output: (1280.0, 800.0),
            zone: SCREEN,
            workspaces: 3,
            active_workspace: 2,
            own_desks: vec![(2, "nova-monitor".into())],
            game: (false, false, false),
            focused: Some(("nova-monitor".into(), "Мониторинг".into())),
            looks: vec![],
            clock: "14:20".into(),
            date: "вс 1 нояб.".into(),
            layout: "RU".into(),
            agents: Agents { count: 0, busy: false, service: 0, sessions: 0, working: 0, waiting: 0, ..Agents::default() },
            tray: vec![],
            pins: vec![],
            pin_drop: 0,
            music: None,
            lit: Lit::default(),
            dev_build: false,
            recording: None,
            away: (0.0, 1.0),
            away_to: None,
            focus: None,
        }))
    }

    /// «Мониторинг» on its own desk: its frame is the whole screen.
    fn monitor() -> Model {
        let window = RestWindow {
            id: WindowId(5),
            frame: SCREEN,
            title: "Мониторинг".into(),
            app_id: "nova-monitor".into(),
            focused: true,
            maximized: false,
            fullscreen: false,
            decorated: true,
            strip: None,
            clear: false,
            shadow: true,
            input: SCREEN,
            dialog: false,
            scale: 1.0,
            alpha: 1.0,
            shade: 0.0,
            tabs: vec![],
            content: (0.0, 44.0),
            surfaces: vec![SurfaceAt { surface: SurfaceId(5), at: (0.0, 0.0), size: (1280.0, 756.0), root: true }],
            spark: false,
            parent: None,
            modal: false,
        };
        let zone = RectF::new(0.0, 32.0, 1280.0, 768.0);
        Model::Windows(Box::new(WindowsModel { zone, windows: vec![window], starts: vec![], spark: false, desks: Default::default() }))
    }

    /// A point on a button of the bar that the window's frame claims too
    /// (its title bar is under the bar).
    fn contested(d: &Drawing) -> (f32, f32) {
        let windows = d.parts_laid(Part::Windows);
        d.parts_laid(Part::Bar)
            .hits
            .iter()
            .map(|h| (h.rect.x + h.rect.w / 2.0, h.rect.y + h.rect.h / 2.0))
            .find(|&(x, y)| windows.top_hit(x, y).is_some_and(|h| !matches!(h.action, nova_shell_ui::Action::Client(_) | nova_shell_ui::Action::Layers(_))))
            .expect("a button of the bar over the window's title bar")
    }

    fn laid(slots: &[Slot]) -> Drawing {
        let t0 = Instant::now();
        let mut d = Drawing::default();
        d.look(look());
        d.frame(vec![bar(), monitor()], slots, t0);
        d.prims(&mut Mono, &mut |_| None, t0);
        d
    }

    #[test]
    fn the_bar_is_over_a_window_as_big_as_the_screen_whatever_order_its_slots_came_in() {
        // The server names the slots in the order it gathers the parts
        // (the bar before the windows), at the same place of the frame:
        // nothing of the frame's own is between them.
        let as_sent = [Slot { part: Part::Bar, at: 1 }, Slot { part: Part::Windows, at: 1 }];
        let as_in_the_scene = [Slot { part: Part::Windows, at: 1 }, Slot { part: Part::Bar, at: 1 }];
        for slots in [as_sent, as_in_the_scene] {
            let d = laid(&slots);
            let at = contested(&d);
            assert_eq!(d.on_top(at), Some(Part::Bar), "the bar's button at {at:?} is the bar's, not the window's; slots {slots:?}");
            assert_eq!(d.shown(), [Part::Windows, Part::Bar], "bottom first, as NovaOS draws them; slots {slots:?}");
        }
    }

    /// Every part there is. A new [`Part`] does not build here until it is
    /// named: each part names the one after it, the last none.
    fn every_part() -> Vec<Part> {
        let mut all = Vec::new();
        let mut next = Some(Part::Toast);
        while let Some(part) = next {
            assert!(!all.contains(&part), "every_part names {part:?} twice: {all:?}");
            all.push(part);
            next = match part {
                Part::Toast => Some(Part::Menus),
                Part::Menus => Some(Part::Bar),
                Part::Bar => Some(Part::Hud),
                Part::Hud => Some(Part::Windows),
                Part::Windows => Some(Part::Notice),
                Part::Notice => Some(Part::Control),
                Part::Control => Some(Part::Command),
                Part::Command => Some(Part::Shot),
                Part::Shot => Some(Part::Password),
                Part::Password => Some(Part::Orb),
                Part::Orb => Some(Part::Lock),
                Part::Lock => None,
            };
        }
        all
    }

    // T2c: the chain of every_part reaches each of its arms. A new part
    // whose line is put past the end (`Part::X => None`, the old end left
    // as it was) builds, yet every_part does not list it, and the checks
    // below, ORDER's and the drawers', never ask about it.

    #[test]
    fn t2c_every_part_reaches_every_arm() {
        chain_check::assert_chain(include_str!("parts.rs"), "every_part", "Part::", every_part);
    }

    /// A copy of nova-comp's `backend/remote/local/chain_check.rs` (tested
    /// there): this crate does not build nova-comp, and tests are not
    /// shared across crates.
    mod chain_check {
        use std::collections::BTreeMap;
        use std::fmt::Debug;

        /// Checks `fn name` in `source` (the file's text): a chain of full
        /// `match` over the variants of `prefix` (`"Part::"`) — no arm for the
        /// rest, one arm a line and a variant, one end, every arm reached from
        /// the first, none twice — whose loop stops on a variant named twice;
        /// then that `listed` (the function itself) returns just that chain.
        /// `listed` runs only once the source is right, so a chain that loops
        /// fails here instead of hanging the test.
        pub(super) fn assert_chain<T: Debug>(source: &str, name: &str, prefix: &str, listed: impl FnOnce() -> Vec<T>) {
            let body = body(source, name);
            let arms = arms(body, name, prefix);
            assert!(!arms.is_empty(), "fn {name} has no `{prefix}A => Some({prefix}B)` arms: no chain of full match");
            let mut next_of = BTreeMap::new();
            for (variant, next) in &arms {
                assert!(next_of.insert(variant.as_str(), next.as_deref()).is_none(), "{name}: {prefix}{variant} has two arms");
            }
            let ends: Vec<&str> = arms.iter().filter(|(_, next)| next.is_none()).map(|(v, _)| v.as_str()).collect();
            assert_eq!(ends.len(), 1, "{name}: the chain ends at one variant, not at {ends:?} (a line `=> None` past the end is never reached)");

            let first = first(body, name, prefix);
            let mut chain: Vec<&str> = Vec::new();
            let mut at = Some(first.as_str());
            while let Some(variant) = at {
                assert!(!chain.contains(&variant), "{name} names {prefix}{variant} twice ({chain:?}): its loop never ends");
                let next = next_of.get(variant).unwrap_or_else(|| panic!("{name} names {prefix}{variant}, which has no arm"));
                chain.push(variant);
                at = *next;
            }
            let unreached: Vec<&str> = arms.iter().map(|(v, _)| v.as_str()).filter(|v| !chain.contains(v)).collect();
            assert!(unreached.is_empty(), "{name}: arms the chain never reaches (a line no variant before it names): {unreached:?}");

            assert!(
                stops_on_repeat(body),
                "{name}: its loop does not stop on a variant named twice (an `assert!` on `all` before `all.push`), so such a chain hangs"
            );
            let listed: Vec<String> = listed().iter().map(|v| ident(&format!("{v:?}"), "").expect("a variant by its Debug")).collect();
            assert_eq!(listed, chain, "{name} returns just its chain, in order");
        }

        /// The text of `fn name` in `source`: from its `fn` to the `}` at the
        /// indentation of its first line.
        fn body<'a>(source: &'a str, name: &str) -> &'a str {
            let head = format!("fn {name}(");
            let start = source.find(&head).unwrap_or_else(|| panic!("no `{head}` in the source"));
            let line = &source[source[..start].rfind('\n').map_or(0, |n| n + 1)..start];
            let indent = &line[..line.len() - line.trim_start().len()];
            let close = format!("\n{indent}}}\n");
            let end = start + source[start..].find(&close).unwrap_or_else(|| panic!("the end of `{head}`"));
            &source[start..end]
        }

        /// The lines of `body` without comments, trimmed, the empty left out.
        fn code(body: &str) -> Vec<&str> {
            body.lines().map(|l| l.split("//").next().unwrap_or("").trim()).filter(|l| !l.is_empty()).collect()
        }

        /// The name `text` starts with past `prefix` (`Part::Bar => …` → `Bar`).
        fn ident(text: &str, prefix: &str) -> Option<String> {
            let name: String = text.strip_prefix(prefix)?.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            (!name.is_empty()).then_some(name)
        }

        /// The arms of the chain: each variant and the one it names after it
        /// (`None` for the last). Any other line with `=>` (`other =>`,
        /// `_other =>`, a binding) is an arm for the rest under a name (T2d).
        fn arms(body: &str, name: &str, prefix: &str) -> Vec<(String, Option<String>)> {
            let lines = code(body);
            let rest: Vec<&str> = lines.iter().copied().filter(|l| l.starts_with("_ =>") || l.starts_with("_ if") || l.contains("| _")).collect();
            assert!(rest.is_empty(), "{name} has an arm for the rest, so a new variant builds without its line: {rest:?}");
            let arm = |l: &str| {
                let (left, right) = l.split_once("=>").unwrap_or_else(|| panic!("{name}: one arm a line, `{prefix}A => Some({prefix}B)`: {l:?}"));
                assert!(!left.contains('|'), "{name}: one arm a variant, each naming its own next: {l:?}");
                let right = right.trim().trim_end_matches(',').trim();
                let next = match right {
                    "None" => None,
                    _ => Some(right.strip_prefix("Some(").and_then(|r| ident(r, prefix))),
                };
                let next = next.map(|n| n.unwrap_or_else(|| panic!("{name}: an arm names the next variant or None: {l:?}")));
                (ident(left, prefix).unwrap_or_else(|| panic!("{name}: an arm of a variant: {l:?}")), next)
            };
            let arms = lines.iter().copied().filter(|l| l.starts_with(prefix)).map(arm).collect();
            let named: Vec<&str> = lines.into_iter().filter(|l| l.contains("=>") && !l.starts_with(prefix)).collect();
            assert!(
                named.is_empty(),
                "{name} has an arm for the rest under a name, not a `{prefix}` variant, so a new variant builds without its line: {named:?}"
            );
            arms
        }

        /// The variant the chain starts at: the first `Some(<prefix>…` before
        /// its `match`.
        fn first(body: &str, name: &str, prefix: &str) -> String {
            let head = format!("Some({prefix}");
            let at = body.find(&head).unwrap_or_else(|| panic!("{name} starts at no `{head}…`"));
            assert!(body.find("match ").is_some_and(|m| at < m), "{name} starts its chain before its match");
            ident(&body[at + "Some(".len()..], prefix).unwrap_or_else(|| panic!("{name}: the first variant"))
        }

        /// Whether the loop of `body` stops on a variant named twice: between
        /// its `while let` and `all.push(` an `assert!` or `panic!` and a look
        /// into the list (`all.contains(`, `all.iter()`).
        fn stops_on_repeat(body: &str) -> bool {
            let (Some(start), Some(push)) = (body.find("while let"), body.find("all.push(")) else { return false };
            let lp = &body[start..push.max(start)];
            (lp.contains("assert!(") || lp.contains("panic!(")) && (lp.contains("all.contains(") || lp.contains("all.iter()"))
        }
    }

    #[test]
    fn t2d_the_copy_fails_on_a_named_arm_for_the_rest() {
        // The copy reads a chain as nova-comp's does (tested there in
        // full): `other =>` or `_other =>` past the end takes a new part
        // just as `_ =>` does, and fails here too.
        let source = |rest: &str| {
            [
                "fn every_x() -> Vec<X> {",
                "    let mut all = Vec::new();",
                "    let mut next = Some(X::A);",
                "    while let Some(x) = next {",
                "        assert!(!all.contains(&x), \"every_x names {x:?} twice\");",
                "        all.push(x);",
                "        next = match x {",
                "            X::A => Some(X::B),",
                "            X::B => None,",
                rest,
                "        };",
                "    }",
                "    all",
                "}",
                "",
            ]
            .join("\n")
        };
        let fails = |rest: &str| {
            let run = std::panic::catch_unwind(|| chain_check::assert_chain(&source(rest), "every_x", "X::", || -> Vec<Part> { panic!("the chain ran") }));
            let payload = run.err()?;
            payload.downcast_ref::<String>().cloned().or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        };
        for rest in ["            other => None,", "            _other => None,", "            _ => None,"] {
            let failed = fails(rest);
            assert!(failed.as_deref().is_some_and(|m| m.contains("for the rest") && m.contains(rest.trim())), "{rest:?}: {failed:?}");
        }
        // Without such a line the chain passes, as before.
        struct V(&'static str);
        impl std::fmt::Debug for V {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.0)
            }
        }
        chain_check::assert_chain(&source(""), "every_x", "X::", || vec![V("A"), V("B")]);
    }

    #[test]
    fn every_part_has_a_drawer() {
        // Each part a frame has a slot for is drawn: none is left without
        // what draws it.
        let t0 = Instant::now();
        let all = every_part();
        let slots: Vec<Slot> = all.iter().map(|&part| Slot { part, at: 0 }).collect();
        let mut d = Drawing::default();
        d.look(look());
        d.frame(vec![], &slots, t0);
        let mut drawn: Vec<Part> = d.prims(&mut Mono, &mut |_| None, t0).into_iter().map(|(p, _)| p).collect();
        drawn.sort();
        let mut want = all.clone();
        want.sort();
        assert_eq!(drawn, want, "every part a frame names is drawn");

        // The drawers are a `match` over `Part`, not a list: a new part
        // breaks the build here until it says what draws it.
        let file = include_str!("parts.rs");
        let code = &file[..file.find("#[cfg(test)]\nmod tests").expect("the tests of parts.rs")];
        let lists: Vec<&str> = code.lines().filter(|l| l.contains("&[(Part,")).map(str::trim).collect();
        assert!(lists.is_empty(), "the parts are drawn from a list, which a new part slips past: {lists:?}");
        for part in all {
            let arm = format!("Part::{part:?}");
            let named = code.match_indices(&arm).any(|(i, _)| {
                let rest = code[i + arm.len()..].trim_start();
                rest.starts_with("=>") || rest.starts_with('|')
            });
            assert!(named, "no arm of a match over Part names what draws {arm}");
        }
    }

    /// T15: a part of this name, as the server names it on the wire (so
    /// that the test builds before the part is added).
    fn new_part(name: &str) -> Part {
        use nova_remote_protocol::wire;
        wire::decode(&wire::encode(&name).unwrap()).unwrap_or_else(|e| panic!("this build has no Part::{name}: {e}"))
    }

    #[test]
    fn new_parts_draw_nothing() {
        // The screenshot overlay, the Wi‑Fi password, the dictation orb and
        // the lock screen: asked for already, drawn by their own tasks
        // later. Until then the server keeps drawing them in its frame, and
        // a slot for one here draws nothing, takes no pointer, wakes nothing.
        let t0 = Instant::now();
        let later = t0 + std::time::Duration::from_millis(16);
        let points = [(10.0, 10.0), (640.0, 400.0), (640.0, 16.0), (1270.0, 790.0)];
        let new: Vec<Part> = ["Shot", "Password", "Orb", "Lock"].into_iter().map(new_part).collect();
        for &part in &new {
            let mut d = drawer(part);
            assert!(d.prims(&look(), &mut Mono, &mut |_| None, t0).is_empty(), "{part:?} draws nothing");
            assert!(!d.step(later), "{part:?} does not move");
            assert_eq!(d.next(t0), None, "{part:?} wakes nothing");
            assert!(d.places().is_empty(), "{part:?} places no pixels");
            for at in points {
                assert!(!d.takes_pointer(at), "{part:?} takes the pointer at {at:?}");
                assert_eq!(d.click(at, t0), None, "{part:?} moves a press at {at:?}");
            }
            assert!(!d.release(t0) && !d.pointer(Some((640.0, 400.0)), t0), "{part:?} answers the pointer");
        }

        // With the bar in the same frame: the bar draws and answers as it does alone.
        let with = |parts: &[Part]| {
            let mut d = Drawing::default();
            d.look(look());
            let slots: Vec<Slot> = parts.iter().map(|&part| Slot { part, at: 0 }).collect();
            d.frame(vec![bar()], &slots, t0);
            d
        };
        let mut all = with(&[new.clone(), vec![Part::Bar]].concat());
        let mut alone = with(&[Part::Bar]);
        let drawn = all.prims(&mut Mono, &mut |_| None, t0);
        for (part, prims) in &drawn {
            if new.contains(part) {
                assert!(prims.is_empty(), "{part:?} draws nothing in a frame");
            }
        }
        let bar_of = |drawn: &[(Part, Vec<Prim>)]| drawn.iter().find(|(p, _)| *p == Part::Bar).map(|(_, prims)| prims.clone());
        assert_eq!(bar_of(&drawn), bar_of(&alone.prims(&mut Mono, &mut |_| None, t0)), "the bar as alone");
        for at in points {
            assert_eq!(all.takes_pointer(at), alone.takes_pointer(at), "the pointer at {at:?} goes where it goes without them");
        }
        assert_eq!(all.step(later), alone.step(later));
        assert_eq!(all.next(t0), alone.next(t0));
        assert_eq!(all.places(), alone.places());
    }

    // T15b: the client asks the server to leave to it only the parts it
    // draws. A server that leaves a part to the client takes it out of its
    // own frame; if the client's drawer of it is a stub, the part is on
    // neither, and the Mac shows what is under it.

    use nova_remote_protocol::scene::local::Draws;

    /// A drawer of [`NOT_YET`] is a stub: it draws nothing, moves nothing,
    /// answers no pointer, alone or in a frame with every part.
    fn is_a_stub(part: Part) -> Result<(), String> {
        let t0 = Instant::now();
        let later = t0 + std::time::Duration::from_millis(16);
        let mut d = drawer(part);
        let points = [(10.0, 10.0), (640.0, 400.0), (640.0, 16.0), (1270.0, 790.0)];
        let quiet = d.prims(&look(), &mut Mono, &mut |_| None, t0).is_empty()
            && !d.step(later)
            && d.next(t0).is_none()
            && d.places().is_empty()
            && points.iter().all(|&at| !d.takes_pointer(at) && d.click(at, t0).is_none());
        if !quiet {
            return Err(format!("{part:?} is on NOT_YET, but its drawer draws or answers: it is no stub"));
        }
        let mut all = Drawing::default();
        all.look(look());
        let slots: Vec<Slot> = every_part().into_iter().map(|part| Slot { part, at: 0 }).collect();
        all.frame(vec![bar(), monitor()], &slots, t0);
        match all.prims(&mut Mono, &mut |_| None, t0).into_iter().find(|(p, _)| *p == part) {
            Some((_, prims)) if !prims.is_empty() => Err(format!("{part:?} is on NOT_YET, but draws {} prims in a frame", prims.len())),
            _ => Ok(()),
        }
    }

    #[test]
    fn t15b_this_client_asks_for_just_the_parts_it_draws() {
        let mut wrong = Vec::new();
        for part in every_part() {
            let draws_here = !NOT_YET.contains(&part);
            match (Draws::ALL.asks(part), draws_here) {
                (true, false) => wrong.push(format!(
                    "Draws::ALL asks the server to leave {part:?} to this client, whose drawer of it is a stub (NOT_YET): a server that does shows it on neither side"
                )),
                (false, true) => wrong.push(format!("{part:?} is drawn here, but Draws::ALL does not ask for it")),
                _ => {}
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
        // The list does not lie: each part on it is laid out here, and its drawer is a stub.
        for part in NOT_YET {
            assert!(ORDER.contains(&part), "{part:?} on NOT_YET is not laid out here");
            is_a_stub(part).unwrap();
        }
    }

    #[test]
    fn t15b_the_lock_screen_and_the_password_window_stay_the_servers_while_not_drawn_here() {
        // The two parts whose absence shows what they hide: without the
        // lock screen the Mac shows the desktop and the windows of a locked
        // session, without the password window what it is over. Asked only
        // once a real drawer of them is here.
        let mut wrong = Vec::new();
        for part in [Part::Lock, Part::Password] {
            if NOT_YET.contains(&part) {
                is_a_stub(part).unwrap();
                if Draws::ALL.asks(part) {
                    wrong.push(format!(
                        "Draws::ALL asks for {part:?}, which this client does not draw: a server that leaves it to the client shows what it hides on the Mac"
                    ));
                }
            } else if !Draws::ALL.asks(part) {
                wrong.push(format!("{part:?} is drawn here, but Draws::ALL does not ask for it"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn t2b_order_is_every_part_once() {
        // `Drawing` lays out only what ORDER lists: a part with its arm in
        // `drawer` but not in ORDER has no place here.
        let mut listed = std::collections::BTreeSet::new();
        let twice: Vec<Part> = ORDER.into_iter().filter(|p| !listed.insert(*p)).collect();
        assert!(twice.is_empty(), "parts twice in ORDER: {twice:?}");
        let all: std::collections::BTreeSet<Part> = every_part().into_iter().collect();
        let missing: Vec<&Part> = all.difference(&listed).collect();
        assert!(missing.is_empty(), "parts this client never lays out (not in ORDER): {missing:?}");
        assert_eq!(listed, all, "ORDER is every part there is");
    }

    // T30: a new accent eases in on the Mac as on NovaOS, with the same
    // code (`nova_theme::Recolor`) on this side's clock. The server sends
    // its look once, with the accent it goes to and the change
    // (`Look::recolor`: from, event, how long ago it started); the parts
    // are laid out in the look of `Drawing::look_now`, whose accent eases
    // in from the moment the look came (the frame it came with,
    // `Drawing::frame`) as the compositor's does.

    use nova_remote_protocol::scene::local::RecolorModel;
    use nova_theme::{Color, Recolor};
    use std::time::Duration;

    const INDIGO: [Color; 2] = [Color::hex(0x7F97F8), Color::hex(0x4B5DDF)];
    const ROSE: [Color; 2] = [Color::hex(0xF28CB4), Color::hex(0xE3578E)];

    /// The bar on screen: a part that takes the look.
    const SHOWN: [Slot; 1] = [Slot { part: Part::Bar, at: 0 }];

    fn millis(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// The look the server sends as its accent goes from indigo to `to`:
    /// the theme in the new accent, and the change.
    fn recoloring(to: [Color; 2], from: [Color; 2], event: u32, ago_ms: u32) -> Look {
        let mut look = look();
        look.theme.accent.chosen = to;
        look.recolor = Some(RecolorModel { from, event, ago_ms });
        look
    }

    /// The compositor's accent `ms` into a change from indigo to rose
    /// (`chrome::appearance`: `Recolor::to`, then a tick a frame).
    fn compositor(ms: u64) -> [Color; 2] {
        let t0 = Instant::now();
        let mut r = Recolor::new(INDIGO);
        r.to(ROSE, t0, true);
        r.tick(t0 + millis(ms));
        r.now()
    }

    fn accent(d: &Drawing) -> [Color; 2] {
        d.look_now().expect("the server sent a look").theme.accent.chosen
    }

    fn close(a: [Color; 2], b: [Color; 2]) -> bool {
        let near = |a: Color, b: Color| (a.r - b.r).abs() < 1e-3 && (a.g - b.g).abs() < 1e-3 && (a.b - b.b).abs() < 1e-3;
        near(a[0], b[0]) && near(a[1], b[1])
    }

    /// The bar on screen in `look`, come at `t0`.
    fn showing(look: Look, t0: Instant) -> Drawing {
        let mut d = Drawing::default();
        d.look(look);
        d.frame(vec![bar()], &SHOWN, t0);
        d.prims(&mut Mono, &mut |_| None, t0);
        d
    }

    #[test]
    fn recolor_runs_on_client_clock() {
        let t0 = Instant::now();
        let mut d = showing(recoloring(ROSE, INDIGO, 1, 0), t0);
        let mut still = showing(look(), t0);
        assert!(!still.step(t0 + millis(16)), "the bar at rest moves nothing: what moves below is the accent");
        d.step(t0);
        assert!(close(accent(&d), INDIGO), "when the look comes the accent is the old one: {:?}", accent(&d));
        for ms in [16, 150, 284] {
            let moving = d.step(t0 + millis(ms));
            let want = compositor(ms);
            assert!(!close(want, INDIGO) && !close(want, ROSE), "{ms} ms is midway");
            assert!(close(accent(&d), want), "at {ms} ms: {:?} here, {want:?} on NovaOS", accent(&d));
            assert!(moving, "at {ms} ms frames are due: the accent moves");
            d.prims(&mut Mono, &mut |_| None, t0 + millis(ms));
        }
        d.step(t0 + millis(300));
        assert!(close(accent(&d), ROSE), "there at 300 ms: {:?}", accent(&d));
        let moving = d.step(t0 + millis(400));
        assert_eq!(accent(&d), ROSE, "past its end: exactly the new accent");
        assert_eq!(moving, still.step(t0 + millis(400)), "and then it moves no more than with no change at all");
    }

    #[test]
    fn recolor_already_under_way_when_sent_goes_on_from_there() {
        // A look sent 100 ms into the change (a frame waited, a client that
        // came in): the colour here is the compositor's of that moment.
        let t0 = Instant::now();
        let mut d = showing(recoloring(ROSE, INDIGO, 1, 100), t0);
        d.step(t0);
        assert!(close(accent(&d), compositor(100)), "{:?} here, {:?} on NovaOS", accent(&d), compositor(100));
        d.step(t0 + millis(50));
        assert!(close(accent(&d), compositor(150)), "{:?} here, {:?} on NovaOS", accent(&d), compositor(150));
        d.step(t0 + millis(200));
        assert!(close(accent(&d), ROSE), "300 ms after it started on the server: {:?}", accent(&d));
        d.step(t0 + millis(216));
        assert_eq!(accent(&d), ROSE, "past its end: exactly the new accent");
        // A change long over when told (or a number from nowhere) is there at once.
        let mut late = showing(recoloring(ROSE, INDIGO, 2, u32::MAX), t0);
        late.step(t0);
        assert_eq!(accent(&late), ROSE, "a change told long after it ended is over");
    }

    #[test]
    fn recolor_with_less_motion_jumps() {
        let t0 = Instant::now();
        let sent = Look { motion: false, ..recoloring(ROSE, INDIGO, 1, 0) };
        let mut d = showing(sent, t0);
        let mut still = showing(Look { motion: false, ..look() }, t0);
        d.step(t0);
        assert_eq!(accent(&d), ROSE, "«Меньше движения»: the new accent at once");
        assert_eq!(d.step(t0 + millis(16)), still.step(t0 + millis(16)), "no frames for it");
    }

    #[test]
    fn a_look_without_recolor_is_drawn_as_it_came() {
        // An older server, or a look changed for another reason: its accent is the one drawn.
        let t0 = Instant::now();
        let mut sent = look();
        sent.theme.accent.chosen = ROSE;
        let mut d = showing(sent, t0);
        d.step(t0 + millis(16));
        assert_eq!(accent(&d), ROSE);
    }

    #[test]
    fn same_event_does_not_restart() {
        let t0 = Instant::now();
        let mut d = showing(recoloring(ROSE, INDIGO, 1, 0), t0);
        d.step(t0);
        d.step(t0 + millis(150));
        // The server tells the look again while it eases: the mode changed,
        // or after a resync it says again what it said, the same change
        // with the time it had then.
        let mut again = recoloring(ROSE, INDIGO, 1, 0);
        again.mode = Mode::Light;
        d.look(again);
        d.frame(vec![], &SHOWN, t0 + millis(150));
        d.step(t0 + millis(150));
        assert_eq!(d.look_now().map(|l| l.mode), Some(Mode::Light), "the new look is taken");
        assert!(close(accent(&d), compositor(150)), "the same change goes on, not again from the old accent: {:?}", accent(&d));
        d.step(t0 + millis(200));
        assert!(close(accent(&d), compositor(200)), "{:?} here, {:?} on NovaOS", accent(&d), compositor(200));
        d.step(t0 + millis(300));
        assert!(close(accent(&d), ROSE), "and it ends when it would have: {:?}", accent(&d));
        // Told once more after it ended: nothing moves again.
        d.look(recoloring(ROSE, INDIGO, 1, 0));
        d.frame(vec![], &SHOWN, t0 + millis(400));
        d.step(t0 + millis(416));
        assert_eq!(accent(&d), ROSE, "an old change told again does not play again");
    }

    #[test]
    fn a_new_change_midway_goes_from_where_the_server_was() {
        // Back to indigo 200 ms into the change to rose: the server tells
        // the colour it was at, and its curve goes from there.
        let t0 = Instant::now();
        let mut d = showing(recoloring(ROSE, INDIGO, 1, 0), t0);
        d.step(t0);
        d.step(t0 + millis(200));
        let mut server = Recolor::new(INDIGO);
        server.to(ROSE, t0, true);
        server.tick(t0 + millis(200));
        let midway = server.now();
        server.to(INDIGO, t0 + millis(200), true);
        d.look(recoloring(INDIGO, midway, 2, 0));
        d.frame(vec![], &SHOWN, t0 + millis(200));
        d.step(t0 + millis(200));
        assert!(close(accent(&d), midway), "it starts where the server was: {:?}", accent(&d));
        server.tick(t0 + millis(350));
        d.step(t0 + millis(350));
        assert!(close(accent(&d), server.now()), "{:?} here, {:?} on NovaOS", accent(&d), server.now());
        d.step(t0 + millis(500));
        assert!(close(accent(&d), INDIGO), "back at the old accent: {:?}", accent(&d));
        d.step(t0 + millis(516));
        assert_eq!(accent(&d), INDIGO, "past its end: exactly the old accent");
    }

    // ---- T-wire (T32): the desktops' strip through the parts ----
    //
    // `Drawn::swipe` and `Drawn::bare` (by default `None` and `true`): the
    // part that draws the windows answers them (`LocalWindows::swipe`,
    // `LocalWindows::bare`), the others do not. `Drawing::swipe` hands the
    // fingers to the shown parts and gives what one tells the server;
    // `Drawing::bare` is true where no shown part has anything.

    use nova_remote_protocol::scene::local::windows::Desks;
    use nova_remote_protocol::Input;
    use nova_shell_live::desks::slide::Swipe;

    const WINDOWS: [Slot; 1] = [Slot { part: Part::Windows, at: 0 }];

    /// Window `id` resting at `frame`, its one surface numbered as it is.
    fn resting(id: u64, frame: RectF) -> RestWindow {
        let Model::Windows(m) = monitor() else { unreachable!() };
        let mut w = m.windows[0].clone();
        w.id = WindowId(id);
        w.frame = frame;
        w.input = frame;
        w.surfaces = vec![SurfaceAt { surface: SurfaceId(id), at: (0.0, 0.0), size: (frame.w, frame.h - 44.0), root: true }];
        w
    }

    /// Desktop 1 of 3 shown with window 5; window 1 on desktop 0, window 2 on desktop 2.
    fn on_desk_1() -> Model {
        let desks = Desks { shown: 1, count: 3, others: vec![(0, vec![resting(1, RectF::new(80.0, 120.0, 600.0, 400.0))]), (2, vec![resting(2, RectF::new(400.0, 200.0, 700.0, 500.0))])], look: None };
        let zone = RectF::new(0.0, 32.0, 1280.0, 768.0);
        Model::Windows(Box::new(WindowsModel { zone, windows: vec![resting(5, RectF::new(300.0, 150.0, 600.0, 400.0))], starts: vec![], spark: false, desks }))
    }

    fn windows_shown(t0: Instant) -> Drawing {
        let mut d = Drawing::default();
        d.look(look());
        d.frame(vec![on_desk_1()], &WINDOWS, t0);
        d.prims(&mut Mono, &mut |_| None, t0);
        d
    }

    #[test]
    fn swipe_and_bare_by_default_answer_nothing() {
        // Guard: a part that does not draw the desktops neither follows
        // the fingers nor covers the desktop (the bar and the dock are
        // told apart by the window, `Live::under`).
        for part in every_part().into_iter().filter(|p| *p != Part::Windows) {
            let mut d = drawer(part);
            assert_eq!(d.swipe(Swipe::Start { dx: -30.0 }, Duration::from_millis(8), "mac-1"), None, "{part:?}");
            assert_eq!(d.swipe(Swipe::End { cancelled: false }, Duration::from_millis(16), "mac-1"), None, "{part:?}");
            assert!(d.bare((640.0, 400.0)), "{part:?} covers nothing by default");
        }
        // Nothing shown: the bare desktop everywhere, no strip.
        let mut d = Drawing::default();
        d.look(look());
        d.frame(vec![on_desk_1()], &[], Instant::now());
        assert!(d.bare((600.0, 300.0)), "the windows are the server's: nothing here covers the desktop");
        assert_eq!(d.swipe(Swipe::Start { dx: -30.0 }, Duration::from_millis(8), "mac-1"), None);
        assert_eq!(d.swipe(Swipe::End { cancelled: false }, Duration::from_millis(16), "mac-1"), None, "no part here carries the strip");
    }

    #[test]
    fn the_desktop_is_bare_where_no_window_drawn_here_is() {
        let d = windows_shown(Instant::now());
        assert!(!d.bare((600.0, 300.0)), "window 5 is there");
        assert!(!d.bare((600.0, 160.0)), "its title bar too");
        assert!(d.bare((100.0, 700.0)), "and below it to the left, nothing: the bare desktop");
        assert!(d.bare((1200.0, 100.0)), "nor at the top right");
    }

    #[test]
    fn the_strip_follows_the_fingers_and_the_lift_tells_the_server_where_to() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut d = windows_shown(t0);
        assert!(d.places().iter().all(|p| p.surface == SurfaceId(5)), "at rest only desktop 1's window is placed");
        // The fingers go left: desktop 2 comes in from the right.
        assert_eq!(d.swipe(Swipe::Start { dx: -32.0 }, ms(8), "mac-1"), None, "nothing for the server until they lift");
        for i in 1..=6u64 {
            assert_eq!(d.swipe(Swipe::Move { dx: -48.0 }, ms(8 + 8 * i), "mac-1"), None);
        }
        d.step(t0 + ms(56));
        d.prims(&mut Mono, &mut |_| None, t0 + ms(56));
        let places = d.places();
        let of = |s: u64| places.iter().find(|p| p.surface == SurfaceId(s)).map(|p| p.rect);
        let (five, two) = (of(5).expect("window 5 still on screen, going left"), of(2).expect("desktop 2's window coming in with the strip"));
        assert!(five.x < 300.0, "window 5 follows the fingers left: {five:?}");
        assert!(two.x < 400.0 + 1280.0 && two.x > 400.0, "window 2 between its place one screen off and its own: {two:?}");
        let told = d.swipe(Swipe::End { cancelled: false }, ms(64), "mac-1");
        let Some(Input::Desk { screen, to, origin }) = told else { panic!("the lift toward desktop 2 tells the server: {told:?}") };
        assert_eq!((screen.as_str(), to), ("mac-1", 2), "the screen it was given, the desktop the strip goes to");
        assert!(origin > 1.0 && origin < 2.0, "from where the strip stood: {origin}");
    }
}
