// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Wi‑Fi password window, drawn by the client (`Part::Password`): the
//! server says whose password it asks for, whether the last was wrong and
//! how many characters are typed ([`PasswordModel`]); this lays it out with
//! the shell's own code ([`nova_shell_ui::build_password`]), as the server
//! would. Its glass buttons go in under this side's pointer and spring back
//! on this side's clock ([`nova_paint::Presses`], the compositor's own
//! springs); the press still goes to the server, which acts on the release.
//! A button Enter or Esc holds on the server ([`PasswordModel::key`]) goes
//! in here from its middle, as there. The keys go to the server, which
//! types them: the text never comes here, only the dots. The button under
//! this side's pointer lights up (`hover`), held or not, as NovaOS lights
//! the hit under its pointer; the presses are one for every screen of the
//! client, as NovaOS keeps them (`chrome/press.rs`).

use super::dock::BitmapOf;
use super::parts::Drawn;
use nova_anim::RectF;
use nova_paint::press::{share, KEY_POINT};
use nova_paint::{Measure, Presses, Prim};
use nova_remote_protocol::scene::local::password::{Asks as WireAsks, PasswordButton, PasswordModel};
use nova_remote_protocol::scene::local::{KeyHeld, Look, Model};
use nova_shell_ui::{build_password, highlights, pressable, Action, Hit, PasswordFor, PasswordView, Pressed, Scene, ShellInput};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

#[derive(Debug, Default)]
pub struct LocalPassword {
    shown: Option<Shown>,
    /// The key the model told is not played yet: done with the look's motion.
    fresh: bool,
    /// What NovaOS keeps once for every screen: shared with the window on
    /// the client's other screens ([`Drawn::other_screen`]).
    held: Rc<RefCell<Held>>,
    /// The button held went down on this screen: this screen's pointer
    /// moves it, the other screens' do not.
    mine: bool,
    /// This side's pointer on the window (`None`: not on it).
    at: Option<(f32, f32)>,
    /// The last layout: where its buttons are.
    laid: Scene,
    /// «Меньше движения» is off, as the last look said.
    motion: bool,
}

/// The glass buttons pressed, the same on every screen.
#[derive(Debug, Default)]
struct Held {
    /// The button a key holds on the server, as last told; played once `fresh`.
    key: Option<KeyHeld<PasswordButton>>,
    /// The press a key began here, while it holds its button.
    by_key: Option<(u64, Action)>,
    /// The glass buttons held or springing back.
    presses: Presses<Action>,
}

/// What the window shows, as the server tells it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// The screen and the part of it the shell is laid out in.
    pub screen: (f32, f32),
    pub zone: RectF,
    /// Whose password it asks for.
    pub asks: Asks,
    /// The last one was not taken.
    pub wrong: bool,
    /// How many characters are typed (the dots); the text stays on the server.
    pub typed: u32,
}

/// Whose password the window asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Asks {
    Network { ssid: String },
    /// A hidden network: its name as typed so far, and whether the keys go there.
    Hidden { name: String, on_name: bool },
}

impl Shown {
    fn of(model: PasswordModel) -> Self {
        let asks = match model.asks {
            WireAsks::Network { ssid } => Asks::Network { ssid },
            WireAsks::Hidden { name, on_name } => Asks::Hidden { name, on_name },
        };
        Shown { screen: model.size, zone: model.zone, asks, wrong: model.wrong, typed: model.typed }
    }

    fn view(&self) -> PasswordView<'_> {
        let kind = match &self.asks {
            Asks::Network { ssid } => PasswordFor::Network { ssid, wrong: self.wrong },
            Asks::Hidden { name, on_name } => PasswordFor::Hidden { name, on_name: *on_name, wrong: self.wrong },
        };
        PasswordView { kind, typed: self.typed as usize }
    }
}

fn action(button: PasswordButton) -> Action {
    match button {
        PasswordButton::Submit => Action::PasswordSubmit,
        PasswordButton::Cancel => Action::PasswordCancel,
    }
}

impl LocalPassword {
    /// The server shows the window as `shown` (`None`: it is closed).
    pub fn show(&mut self, shown: Option<Shown>, _now: Instant) {
        if shown.is_none() {
            self.laid = Scene::default();
        }
        self.shown = shown;
    }

    /// The key the server told: a new press goes in from the middle, a
    /// key let go lets its button spring back.
    fn play_key(&mut self, now: Instant) {
        let held = &mut *self.held.borrow_mut();
        let told = held.key.map(|k| (k.since, action(k.button)));
        if told == held.by_key {
            return;
        }
        if let Some((_, key)) = held.by_key.take() {
            if held.presses.held() == Some(&key) {
                held.presses.release(now, self.motion);
            }
        }
        if let Some((since, pressed)) = told {
            held.presses.press(pressed.clone(), KEY_POINT, now, self.motion);
            held.by_key = Some((since, pressed));
        }
    }

    /// The hit under the pointer at `at` that lights up there, as the
    /// compositor hands it to the shell (`hover`).
    fn lit(&self, at: Option<(f32, f32)>) -> Option<Hit> {
        at.and_then(|at| self.laid.top_hit(at.0, at.1)).filter(|h| highlights(&h.action)).cloned()
    }
}

impl Drawn for LocalPassword {
    fn model(&mut self, model: Model, now: Instant) {
        let Model::Password(model) = model else { return };
        {
            let held = &mut *self.held.borrow_mut();
            self.fresh |= held.key != model.key;
            held.key = model.key;
        }
        self.show(Some(Shown::of(model)), now);
    }

    fn told_motion(&mut self, motion: bool) {
        self.motion = motion;
    }

    /// Closed on the server with a key or a button still held: the release
    /// never comes (the window closes in the same handler), and NovaOS lets
    /// its presses go then. Opened again, its buttons are at rest.
    fn gone(&mut self, _now: Instant) {
        *self.held.borrow_mut() = Held::default();
        self.fresh = false;
        self.mine = false;
    }

    fn other_screen(&self) -> Option<Box<dyn Drawn>> {
        Some(Box::new(LocalPassword { held: Rc::clone(&self.held), ..LocalPassword::default() }))
    }

    fn prims(&mut self, look: &Look, m: &mut dyn Measure, _bitmap_of: &mut BitmapOf, now: Instant) -> Vec<Prim> {
        self.motion = look.motion;
        if std::mem::take(&mut self.fresh) {
            self.play_key(now);
        }
        let Some(shown) = &self.shown else { return Vec::new() };
        let pressed: Vec<Pressed> = {
            let held = self.held.borrow();
            let by_key = held.by_key.as_ref().map(|(_, a)| a);
            held.presses.view().into_iter().map(|(action, press)| Pressed { by_key: by_key == Some(&action), action, press }).collect()
        };
        let bare = ShellInput::bare(shown.screen, shown.zone, &look.theme, look.mode, look.solid);
        let input = ShellInput { password: Some(shown.view()), pressed: &pressed, blur: look.blur, ..bare };
        self.laid = build_password(&input, m);
        // Lit where this layout has the hit under the pointer, its light from the pointer.
        if let (Some(hover), Some(at)) = (self.lit(self.at), self.at) {
            self.laid = build_password(&ShellInput { hover: Some(&hover), pointer: at, ..input }, m);
        }
        self.laid.prims.clone()
    }

    fn step(&mut self, now: Instant) -> bool {
        let laid = &self.laid;
        self.fresh | self.held.borrow_mut().presses.tick(now, |a| laid.hits.iter().any(|h| h.action == *a))
    }

    /// Modal: the whole screen while it is up.
    fn takes_pointer(&self, at: (f32, f32)) -> bool {
        self.shown.is_some() && self.laid.top_hit(at.0, at.1).is_some()
    }

    /// The button under the pointer lights up, its light from the pointer.
    /// Off the button held here it springs back, back on it goes in again;
    /// a key's press does not follow the pointer.
    fn pointer(&mut self, at: Option<(f32, f32)>, now: Instant) -> bool {
        let lit = self.lit(at);
        let looks = lit != self.lit(self.at) || (lit.is_some() && at != self.at);
        self.at = at;
        let held = &mut *self.held.borrow_mut();
        if !self.mine || held.by_key.is_some() {
            return looks;
        }
        let Some(pressed) = held.presses.held().cloned() else { return looks };
        let on = at.and_then(|at| self.laid.top_hit(at.0, at.1).filter(|h| h.action == pressed).map(|h| share(h.rect, at)));
        held.presses.over(on, now, self.motion) | looks
    }

    /// A glass button goes in where it is pressed; the press goes to the
    /// server where it is, which is where the server has the window.
    fn click(&mut self, at: (f32, f32), now: Instant) -> Option<(f32, f32)> {
        if let Some(hit) = self.laid.top_hit(at.0, at.1).filter(|h| pressable(&h.action)) {
            let held = &mut *self.held.borrow_mut();
            held.by_key = None;
            held.presses.press(hit.action.clone(), share(hit.rect, at), now, self.motion);
            self.mine = true;
        }
        None
    }

    fn release(&mut self, now: Instant) -> bool {
        self.mine = false;
        let held = &mut *self.held.borrow_mut();
        held.by_key.is_none() && held.presses.release(now, self.motion).is_some()
    }

    #[cfg(test)]
    fn laid(&self) -> &Scene {
        &self.laid
    }
}

#[cfg(test)]
mod tests {
    // T43: the Mac draws the window with the shell's own code, its glass
    // buttons pressed under the Mac's pointer on the Mac's clock; what it
    // draws is what the server's full scene has of the window, at rest,
    // with a button pressed and after a wrong password.

    use super::*;
    use crate::local::testkit::Mono;
    use nova_paint::press::share;
    use nova_paint::Presses;
    use nova_shell_ui::{Action, PasswordFor, PasswordView, Pressed, Scene, ShellInput};
    use nova_theme::{Mode, Theme};
    use std::time::Duration;

    const SCREEN: (f32, f32) = (1280.0, 800.0);
    const ZONE: RectF = RectF { x: 0.0, y: 0.0, w: 1280.0, h: 800.0 };

    fn theme() -> Theme {
        Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap()
    }

    fn look() -> Look {
        Look { theme: theme(), mode: Mode::Dark, blur: true, solid: false, motion: true, recolor: None }
    }

    fn at(t: Instant, ms: u64) -> Instant {
        t + Duration::from_millis(ms)
    }

    fn network(typed: u32, wrong: bool) -> Shown {
        Shown { screen: SCREEN, zone: ZONE, asks: Asks::Network { ssid: "Дом‑5G".into() }, wrong, typed }
    }

    fn hidden(on_name: bool) -> Shown {
        Shown { asks: Asks::Hidden { name: "Скрытая".into(), on_name }, ..network(9, false) }
    }

    /// The server's own scene with the window of `shown` up, buttons
    /// `pressed`, the pointer at `pointer` on this screen (`None`: on
    /// another), and without the window. As the compositor builds it
    /// (render.rs: `hover_on`, `pointer`): the top hit under the pointer
    /// lights up if it is one that [`nova_shell_ui::highlights`], and the
    /// light of a glass button comes from the pointer.
    fn scenes(look: &Look, shown: &Shown, pressed: &[Pressed], pointer: Option<(f32, f32)>) -> (Scene, Scene) {
        let kind = match &shown.asks {
            Asks::Network { ssid } => PasswordFor::Network { ssid, wrong: shown.wrong },
            Asks::Hidden { name, on_name } => PasswordFor::Hidden { name, on_name: *on_name, wrong: shown.wrong },
        };
        let bare = || ShellInput { blur: look.blur, ..ShellInput::bare(shown.screen, shown.zone, &look.theme, look.mode, look.solid) };
        let view = || PasswordView { kind, typed: shown.typed as usize };
        let first = nova_shell_ui::build(&ShellInput { password: Some(view()), pressed, ..bare() }, &mut Mono);
        let hover = pointer.and_then(|(x, y)| first.top_hit(x, y).filter(|h| nova_shell_ui::highlights(&h.action)).cloned());
        let with = match (&hover, pointer) {
            (Some(hit), Some(at)) => nova_shell_ui::build(&ShellInput { password: Some(view()), pressed, hover: Some(hit), pointer: at, ..bare() }, &mut Mono),
            _ => first,
        };
        (with, nova_shell_ui::build(&bare(), &mut Mono))
    }

    /// What the server's scene has of the window: the run of prims it puts in.
    fn server(look: &Look, shown: &Shown, pressed: &[Pressed]) -> Vec<Prim> {
        server_at(look, shown, pressed, None)
    }

    /// [`server`] with the server's pointer at `pointer` on this screen.
    fn server_at(look: &Look, shown: &Shown, pressed: &[Pressed], pointer: Option<(f32, f32)>) -> Vec<Prim> {
        let (with, without) = scenes(look, shown, pressed, pointer);
        let (a, b) = (&with.prims, &without.prims);
        let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
        assert_eq!(head + tail, b.len(), "the window is one run of prims in the server's scene");
        let window = a[head..a.len() - tail].to_vec();
        assert!(matches!(window.first(), Some(Prim::Plate { id, .. }) if id == "password-shade"), "the window starts with its shade");
        window
    }

    /// Where the server's scene has the button of `action`.
    fn button(look: &Look, shown: &Shown, action: Action) -> RectF {
        let (with, _) = scenes(look, shown, &[], None);
        with.hits.iter().find(|h| h.action == action).map(|h| h.rect).unwrap_or_else(|| panic!("no {action:?} on the server"))
    }

    /// `prims` as `want`, told apart by their count when they differ.
    fn same(prims: &[Prim], want: &[Prim], what: &str) {
        assert!(prims == want, "{what}: {} prims on the Mac, {} on the server", prims.len(), want.len());
    }

    fn drawn(d: &mut LocalPassword, now: Instant) -> Vec<Prim> {
        d.prims(&look(), &mut Mono, &mut |_| None, now)
    }

    #[test]
    fn at_rest_the_mac_draws_the_servers_window() {
        let t0 = Instant::now();
        let mut d = LocalPassword::default();
        d.show(Some(network(5, false)), t0);
        let prims = drawn(&mut d, t0);
        assert!(!prims.is_empty(), "the window is drawn on the Mac");
        same(&prims, &server(&look(), &network(5, false), &[]), "at rest");
        assert!(!d.step(at(t0, 16)), "at rest nothing moves");
        // A key typed on the server: one dot more, as the server draws it.
        d.show(Some(network(6, false)), at(t0, 20));
        let prims = drawn(&mut d, at(t0, 20));
        same(&prims, &server(&look(), &network(6, false), &[]), "a dot more");
        assert!(prims.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id == "password-dot-5")), "six dots");
    }

    #[test]
    fn a_wrong_password_and_a_hidden_network_look_as_on_the_server() {
        let t0 = Instant::now();
        for (name, shown) in [("wrong", network(8, true)), ("the hidden one's name", hidden(true)), ("the hidden one's password", hidden(false))] {
            let mut d = LocalPassword::default();
            d.show(Some(shown.clone()), t0);
            same(&drawn(&mut d, t0), &server(&look(), &shown, &[]), name);
        }
        let mut d = LocalPassword::default();
        d.show(Some(network(8, true)), t0);
        let said = drawn(&mut d, t0).iter().any(|p| matches!(p, Prim::Text { text, .. } if text.contains("не приняла пароль")));
        assert!(said, "the Mac says the network did not take it");
    }

    #[test]
    fn a_glass_button_lights_under_the_macs_pointer_as_on_the_server() {
        let t0 = Instant::now();
        let shown = network(5, false);
        let rest = server(&look(), &shown, &[]);
        let mut d = LocalPassword::default();
        d.show(Some(shown.clone()), t0);
        drawn(&mut d, t0);
        let rect = button(&look(), &shown, Action::PasswordSubmit);
        let down = (rect.x + 12.0, rect.y + 10.0);
        assert!(d.takes_pointer(down));
        // T43b: the pointer comes onto the button before it goes down, as
        // on the Mac; on the server the button under it is lit as well as
        // pressed (`hover`), its light from the pointer.
        d.pointer(Some(down), t0);
        assert_eq!(d.click(down, t0), None, "the press goes to the server where it is: the window is where the server has it");
        // The compositor's own springs, on the same clock.
        let mut springs = Presses::default();
        springs.press(Action::PasswordSubmit, share(rect, down), t0, true);
        for ms in [16, 40, 120] {
            assert!(d.step(at(t0, ms)), "{ms} ms in: the button still goes in");
            springs.tick(at(t0, ms), |_| true);
            let prims = drawn(&mut d, at(t0, ms));
            same(&prims, &server_at(&look(), &shown, &pressed(&springs, false), Some(down)), &format!("{ms} ms in"));
            assert!(prims != rest, "{ms} ms in: the button looks pressed");
        }
    }

    /// The springs' presses as the compositor hands them to the shell.
    fn pressed(springs: &Presses<Action>, by_key: bool) -> Vec<Pressed> {
        springs.view().into_iter().map(|(action, press)| Pressed { action, press, by_key }).collect()
    }

    // T43b: this test asked for the bare rest with the pointer still on
    // «Отмена» after the release. NovaOS does not draw that: a glass
    // button held does not grab the pointer (input/mod.rs: the press on it
    // returns before `pointer.button`), so the button under the pointer
    // stays lit (`hover`) and comes to rest lit; only off it is it the
    // bare rest.
    #[test]
    fn let_go_it_springs_back_lit_under_the_pointer_and_off_it_to_rest() {
        let t0 = Instant::now();
        let shown = network(5, false);
        let rest = server(&look(), &shown, &[]);
        let mut d = LocalPassword::default();
        d.show(Some(shown.clone()), t0);
        drawn(&mut d, t0);
        let rect = button(&look(), &shown, Action::PasswordCancel);
        let down = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        d.pointer(Some(down), t0);
        d.click(down, t0);
        d.step(at(t0, 60));
        assert!(d.pointer(Some((5.0, 5.0)), at(t0, 60)), "off the button it springs back");
        assert!(d.pointer(Some(down), at(t0, 80)), "back on it, it goes in again");
        assert!(d.release(at(t0, 100)), "a button was held");
        let mut now = at(t0, 100);
        while d.step(now) {
            now += Duration::from_millis(16);
            assert!(now < at(t0, 5000), "it comes to rest");
        }
        let lit = drawn(&mut d, now);
        same(&lit, &server_at(&look(), &shown, &[], Some(down)), "at rest under the pointer: lit, as on the server");
        assert!(lit != rest, "under the pointer it is not the bare rest");
        assert!(!d.step(now + Duration::from_millis(16)) && !d.release(now), "nothing held, nothing moves");
        assert!(d.pointer(Some((5.0, 5.0)), now), "off it, its light goes");
        same(&drawn(&mut d, now), &rest, "off it, at rest");
        assert!(!d.step(now + Duration::from_millis(16)), "at rest nothing moves");
    }

    #[test]
    fn the_macs_pointer_on_a_glass_button_lights_it_as_on_the_server() {
        let t0 = Instant::now();
        let shown = network(5, false);
        let rest = server(&look(), &shown, &[]);
        let mut d = LocalPassword::default();
        d.show(Some(shown.clone()), t0);
        same(&drawn(&mut d, t0), &rest, "nothing under the pointer yet");
        let field = rest.iter().find_map(|p| match p {
            Prim::Plate { id, rect, .. } if id == "password-field" => Some(*rect),
            _ => None,
        });
        let field = field.expect("the server's window has its field");
        let mut now = t0;
        for action in [Action::PasswordSubmit, Action::PasswordCancel] {
            let rect = button(&look(), &shown, action.clone());
            let on = (rect.x + rect.w * 0.3, rect.y + rect.h / 2.0);
            now += Duration::from_millis(50);
            assert!(d.pointer(Some(on), now), "onto {action:?}: it looks different");
            let lit = drawn(&mut d, now);
            same(&lit, &server_at(&look(), &shown, &[], Some(on)), &format!("{action:?} under the pointer"));
            assert!(lit != rest, "{action:?} lights up under the pointer");
            assert!(!d.step(now + Duration::from_millis(16)), "{action:?} lit: nothing moves");
            // Along the button its light follows the pointer, as there.
            let along = (rect.x + rect.w * 0.7, rect.y + rect.h * 0.3);
            let changed = d.pointer(Some(along), now);
            let moved = drawn(&mut d, now);
            same(&moved, &server_at(&look(), &shown, &[], Some(along)), &format!("{action:?} along it"));
            assert!(changed || moved == lit, "{action:?}: what looks different is told");
            // Off the buttons: on the field, on the shade, off the window.
            for off in [Some((field.x + 30.0, field.y + field.h / 2.0)), Some((20.0, 20.0)), None] {
                let before = drawn(&mut d, now);
                let changed = d.pointer(off, now);
                let prims = drawn(&mut d, now);
                same(&prims, &rest, &format!("{action:?}, the pointer at {off:?}"));
                assert!(changed || prims == before, "{off:?}: what looks different is told");
                d.pointer(Some(on), now);
            }
        }
    }

    #[test]
    fn held_its_button_the_pointer_lights_the_one_it_is_on() {
        // NovaOS: a glass button held does not grab the pointer, so the
        // other button lights under it while the held one springs back; a
        // key's press keeps its light in the middle, lit or not.
        let t0 = Instant::now();
        let shown = network(5, false);
        let mut d = LocalPassword::default();
        d.show(Some(shown.clone()), t0);
        drawn(&mut d, t0);
        let submit = button(&look(), &shown, Action::PasswordSubmit);
        let cancel = button(&look(), &shown, Action::PasswordCancel);
        let down = (submit.x + 14.0, submit.y + 12.0);
        let onto = (cancel.x + cancel.w / 2.0, cancel.y + cancel.h / 2.0);
        let mut springs = Presses::default();
        d.pointer(Some(down), t0);
        d.click(down, t0);
        springs.press(Action::PasswordSubmit, share(submit, down), t0, true);
        d.step(at(t0, 40));
        springs.tick(at(t0, 40), |_| true);
        assert!(d.pointer(Some(onto), at(t0, 40)), "onto «Отмена»");
        springs.over(None, at(t0, 40), true);
        for ms in [56, 120] {
            d.step(at(t0, ms));
            springs.tick(at(t0, ms), |_| true);
            same(&drawn(&mut d, at(t0, ms)), &server_at(&look(), &shown, &pressed(&springs, false), Some(onto)), &format!("{ms} ms in, held on «Подключиться», on «Отмена»"));
        }
        d.release(at(t0, 130));

        // Enter holds «Подключиться» on the server; the Mac's pointer on either button.
        let model = |key| Model::Password(PasswordModel { size: SCREEN, zone: ZONE, asks: WireAsks::Network { ssid: "Дом‑5G".into() }, wrong: false, typed: 5, key });
        let t1 = at(t0, 2000);
        let mut d = LocalPassword::default();
        d.model(model(None), t1);
        drawn(&mut d, t1);
        d.model(model(Some(KeyHeld { button: PasswordButton::Submit, since: 3 })), t1);
        d.step(t1);
        drawn(&mut d, t1);
        let mut springs = Presses::default();
        springs.press(Action::PasswordSubmit, KEY_POINT, t1, true);
        for (ms, p) in [(30, onto), (60, down)] {
            d.pointer(Some(p), at(t1, ms));
            d.step(at(t1, ms));
            springs.tick(at(t1, ms), |_| true);
            same(&drawn(&mut d, at(t1, ms)), &server_at(&look(), &shown, &pressed(&springs, true), Some(p)), &format!("Enter held, the pointer at {p:?}"));
        }
    }

    #[test]
    fn a_press_off_the_buttons_lights_nothing() {
        let t0 = Instant::now();
        let shown = network(5, false);
        let mut d = LocalPassword::default();
        d.show(Some(shown.clone()), t0);
        drawn(&mut d, t0);
        // On the window's field and on the shade around it.
        let field = server(&look(), &shown, &[]).iter().find_map(|p| match p {
            Prim::Plate { id, rect, .. } if id == "password-field" => Some(*rect),
            _ => None,
        });
        let field = field.expect("the server's window has its field");
        for down in [(field.x + 30.0, field.y + field.h / 2.0), (20.0, 20.0)] {
            assert_eq!(d.click(down, t0), None);
            assert!(!d.step(at(t0, 16)), "{down:?}: nothing goes in");
            same(&drawn(&mut d, at(t0, 16)), &server(&look(), &shown, &[]), &format!("{down:?}"));
            d.release(at(t0, 20));
        }
    }

    #[test]
    fn while_shown_it_takes_the_whole_screen_and_closed_nothing() {
        let t0 = Instant::now();
        let mut d = LocalPassword::default();
        d.show(Some(network(5, false)), t0);
        drawn(&mut d, t0);
        // Modal, as on the server: nothing under it takes the pointer.
        for p in [(5.0, 5.0), (640.0, 400.0), (1275.0, 795.0), (640.0, 790.0)] {
            assert!(d.takes_pointer(p), "the window takes the pointer at {p:?}");
        }
        d.show(None, at(t0, 30));
        assert!(drawn(&mut d, at(t0, 30)).is_empty(), "closed, nothing is drawn");
        assert!(!d.takes_pointer((640.0, 400.0)) && !d.step(at(t0, 46)), "closed, it takes nothing and moves nothing");
    }

    #[test]
    fn a_key_held_on_the_server_lights_its_button_from_the_middle_as_there() {
        use nova_paint::press::KEY_POINT;
        let t0 = Instant::now();
        let shown = network(5, false);
        let rest = server(&look(), &shown, &[]);
        let model = |key| Model::Password(PasswordModel { size: SCREEN, zone: ZONE, asks: WireAsks::Network { ssid: "Дом‑5G".into() }, wrong: false, typed: 5, key });
        let mut d = LocalPassword::default();
        d.model(model(None), t0);
        same(&drawn(&mut d, t0), &rest, "no key holds a button");
        // Enter went down on the server: the same press, from the middle, on this clock.
        d.model(model(Some(KeyHeld { button: PasswordButton::Submit, since: 7 })), t0);
        assert!(d.step(t0), "the key's press is due");
        drawn(&mut d, t0);
        let mut springs = Presses::default();
        springs.press(Action::PasswordSubmit, KEY_POINT, t0, true);
        for ms in [16, 60] {
            assert!(d.step(at(t0, ms)), "{ms} ms in: the button still goes in");
            springs.tick(at(t0, ms), |_| true);
            let pressed: Vec<Pressed> = springs.view().into_iter().map(|(action, press)| Pressed { action, press, by_key: true }).collect();
            let prims = drawn(&mut d, at(t0, ms));
            same(&prims, &server(&look(), &shown, &pressed), &format!("{ms} ms in"));
            assert!(prims != rest, "{ms} ms in: the button looks pressed");
        }
        assert!(!d.release(at(t0, 70)), "the key holds it, not this pointer");
        // The key went up: the button springs back to rest.
        d.model(model(None), at(t0, 80));
        let mut now = at(t0, 80);
        while d.step(now) {
            drawn(&mut d, now);
            now += Duration::from_millis(16);
            assert!(now < at(t0, 5000), "it comes to rest");
        }
        same(&drawn(&mut d, now), &rest, "at rest again");
    }

    // T43b: the window as the parts of a screen draw it ([`Drawing`]):
    // models and slots as the server sends them.

    use crate::local::parts::Drawing;
    use nova_remote_protocol::scene::local::{Part, Slot};

    const SLOT: [Slot; 1] = [Slot { part: Part::Password, at: 0 }];

    /// The window for «Дом‑5G» on a screen of `size`, as the wire has it.
    fn wire(size: (f32, f32), wrong: bool, key: Option<PasswordButton>) -> Model {
        let zone = RectF { x: 0.0, y: 0.0, w: size.0, h: size.1 };
        let key = key.map(|button| KeyHeld { button, since: 11 });
        Model::Password(PasswordModel { size, zone, asks: WireAsks::Network { ssid: "Дом‑5G".into() }, wrong, typed: 5, key })
    }

    /// The same window as the server's scene of that screen has it.
    fn on(size: (f32, f32), wrong: bool) -> Shown {
        Shown { screen: size, zone: RectF { x: 0.0, y: 0.0, w: size.0, h: size.1 }, ..network(5, wrong) }
    }

    /// What `d` draws of the window at `now`.
    fn window(d: &mut Drawing, now: Instant) -> Vec<Prim> {
        d.prims(&mut Mono, &mut |_| None, now).into_iter().find(|(p, _)| *p == Part::Password).map(|(_, prims)| prims).unwrap_or_default()
    }

    #[test]
    fn a_window_gone_from_the_frame_with_its_key_held_comes_back_at_rest() {
        // A wrong password and Enter: on the server the key's release lets
        // the button go and closes the window in the same handler
        // (chrome/press.rs `release_key` → `submit_password`), so no model
        // with the key let go ever comes: the frames just have no slot for
        // the window. When the join fails it opens again, `wrong`, and in
        // NovaOS its button is long at rest. The same for Esc and «Отмена».
        for button in [PasswordButton::Submit, PasswordButton::Cancel] {
            let t0 = Instant::now();
            let mut d = Drawing::default();
            d.look(look());
            d.frame(vec![wire(SCREEN, false, None)], &SLOT, t0);
            window(&mut d, t0);
            d.frame(vec![wire(SCREEN, false, Some(button))], &SLOT, at(t0, 10));
            for ms in [10, 26, 60] {
                d.step(at(t0, ms));
                window(&mut d, at(t0, ms));
            }
            assert!(window(&mut d, at(t0, 60)) != server(&look(), &on(SCREEN, false), &[]), "{button:?}: the key holds it in");
            // The window closed: a frame without it, and frames with nothing new.
            d.frame(Vec::new(), &[], at(t0, 80));
            for ms in [80, 96, 400] {
                d.step(at(t0, ms));
                assert!(window(&mut d, at(t0, ms)).is_empty(), "{button:?}: closed, nothing is drawn");
            }
            // Seconds later the join failed: the window again, the last password wrong.
            let back = at(t0, 4000);
            d.frame(vec![wire(SCREEN, true, None)], &SLOT, back);
            let rest = server(&look(), &on(SCREEN, true), &[]);
            for ms in [0, 16, 100] {
                d.step(at(back, ms));
                same(&window(&mut d, at(back, ms)), &rest, &format!("{button:?}: opened again, {ms} ms in, its button is at rest"));
            }
            assert!(!d.step(at(back, 116)), "{button:?}: nothing springs back");
        }
    }

    #[test]
    fn a_press_on_one_screen_presses_the_button_on_every_screen() {
        // NovaOS keeps one press per action for every screen (chrome/press.rs
        // `ShellPresses`), and the window is in the scene of each: the
        // button goes in on every screen, lit where it went down (as a share
        // of the button), and springs back on all of them; the pointer
        // lights it only on its own.
        let (a_size, b_size) = (SCREEN, (1920.0, 1080.0));
        let t0 = Instant::now();
        let mut a = Drawing::default();
        let mut b = a.other_screen();
        for (d, size) in [(&mut a, a_size), (&mut b, b_size)] {
            d.look(look());
            d.frame(vec![wire(size, false, None)], &SLOT, t0);
            window(d, t0);
        }
        let b_rest = server(&look(), &on(b_size, false), &[]);
        same(&window(&mut b, t0), &b_rest, "the other screen at rest");
        let rect = button(&look(), &on(a_size, false), Action::PasswordSubmit);
        let down = (rect.x + 20.0, rect.y + 12.0);
        a.pointer(Some(down), t0);
        a.click(down, t0);
        let mut springs = Presses::default();
        springs.press(Action::PasswordSubmit, share(rect, down), t0, true);
        for ms in [16, 60] {
            a.step(at(t0, ms));
            window(&mut a, at(t0, ms));
            assert!(b.step(at(t0, ms)), "{ms} ms in: on the other screen too the button goes in");
            springs.tick(at(t0, ms), |_| true);
            let prims = window(&mut b, at(t0, ms));
            same(&prims, &server(&look(), &on(b_size, false), &pressed(&springs, false)), &format!("the other screen, {ms} ms in"));
            assert!(prims != b_rest, "{ms} ms in: pressed on the other screen");
        }
        // Off the button on the first screen: it springs back on both.
        a.pointer(Some((5.0, 5.0)), at(t0, 80));
        springs.over(None, at(t0, 80), true);
        for ms in [96, 130] {
            a.step(at(t0, ms));
            b.step(at(t0, ms));
            springs.tick(at(t0, ms), |_| true);
            same(&window(&mut b, at(t0, ms)), &server(&look(), &on(b_size, false), &pressed(&springs, false)), &format!("off it, the other screen, {ms} ms in"));
        }
        // Let go: at rest on both.
        a.release(at(t0, 140));
        let mut now = at(t0, 140);
        while a.step(now) | b.step(now) {
            window(&mut a, now);
            window(&mut b, now);
            now += Duration::from_millis(16);
            assert!(now < at(t0, 5000), "it comes to rest");
        }
        same(&window(&mut b, now), &b_rest, "the other screen at rest again");
    }

    // Audit 6 of «Remote Navision» (as T54b for the orb): a look told
    // between two layouts holds from then on, not from the next layout:
    // «Меньше движения» turned on, a glass button pressed before the window
    // is drawn again goes in at once, as NovaOS's.
    #[test]
    fn a_press_after_less_motion_was_told_goes_in_at_once() {
        let t0 = Instant::now();
        let shown = network(5, false);
        let mut d = LocalPassword::default();
        d.show(Some(shown.clone()), t0);
        drawn(&mut d, t0);
        d.told_motion(false);
        let rect = button(&look(), &shown, Action::PasswordSubmit);
        let down = (rect.x + 12.0, rect.y + 10.0);
        d.pointer(Some(down), at(t0, 10));
        d.click(down, at(t0, 10));
        assert!(!d.step(at(t0, 26)), "with less motion it is in at once: no frames for it");
    }
}
