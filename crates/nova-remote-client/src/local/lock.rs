// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The lock screen, drawn by the client (`Part::Lock`): the server says
//! what it shows and when the caret's blink and the last shake started
//! ([`LockModel`]); this lays it out with the shell's own code
//! ([`nova_shell_ui::build_lock`]) and runs the caret and the shake on this
//! side's clock with the shell's own look ([`LockLook`]), as the server
//! would. The same moment told again keeps this side's clock.

use super::dock::BitmapOf;
use super::parts::Drawn;
use super::shot::came;
use nova_paint::{Measure, Prim};
use nova_remote_protocol::scene::local::lock::{LockButton as WireButton, LockModel, LockMoment};
use nova_remote_protocol::scene::local::{Look, Model};
use nova_shell_ui::{build_lock, LockButton, LockLook, LockUser, LockView, ShellInput};
use std::time::Instant;

#[derive(Debug, Default)]
pub struct LocalLock {
    /// What the screen shows, as the server told it last.
    shown: Option<Box<LockModel>>,
    /// The blink's and the shake's moments: the server's number and when
    /// they happened on this side's clock.
    woke: Option<(u64, Option<Instant>)>,
    shaken: Option<(u64, Option<Instant>)>,
    /// The caret and the shake on this side's clock.
    look: LockLook,
    /// «Меньше движения» is off, as the last look said.
    motion: bool,
}

fn button(button: WireButton) -> LockButton {
    match button {
        WireButton::Sleep => LockButton::Sleep,
        WireButton::Reboot => LockButton::Reboot,
        WireButton::PowerOff => LockButton::PowerOff,
        WireButton::SwitchUser => LockButton::SwitchUser,
    }
}

fn told(m: Option<LockMoment>) -> Option<(u64, std::time::Duration)> {
    m.map(|m| (m.started, m.ago()))
}

impl LocalLock {
    /// The caret is lit at `now`, as the server lights it: awake, nothing being checked.
    fn caret(&self, shown: &LockModel, now: Instant) -> bool {
        shown.awake && !shown.checking && self.look.caret(now, self.motion)
    }
}

impl Drawn for LocalLock {
    fn model(&mut self, model: Model, now: Instant) {
        let Model::Lock(model) = model else { return };
        self.woke = came(self.woke, told(model.woke), now);
        self.shaken = came(self.shaken, told(model.shaken), now);
        self.look = LockLook::of(self.woke.and_then(|(_, at)| at), self.shaken.and_then(|(_, at)| at));
        self.shown = Some(model);
    }

    fn told_motion(&mut self, motion: bool) {
        self.motion = motion;
    }

    fn prims(&mut self, look: &Look, m: &mut dyn Measure, _bitmap_of: &mut BitmapOf, now: Instant) -> Vec<Prim> {
        self.motion = look.motion;
        let Some(shown) = &self.shown else { return Vec::new() };
        let users: Vec<LockUser> = shown.users.iter().map(|u| LockUser { name: &u.name, initial: &u.initial }).collect();
        let buttons: Vec<LockButton> = shown.buttons.iter().copied().map(button).collect();
        let (shake, fade) = self.look.field(now, self.motion);
        let view = LockView {
            users: &users,
            selected: shown.selected as usize,
            typed: shown.typed as usize,
            checking: shown.checking,
            message: shown.message.as_deref(),
            clock: &shown.clock,
            date: &shown.date,
            buttons: &buttons,
            layout: &shown.layout,
            caps: shown.caps,
            caret: self.caret(shown, now),
            shake,
            fade,
            awake: shown.awake,
        };
        let bare = ShellInput::bare(shown.size, shown.zone, &look.theme, look.mode, look.solid);
        build_lock(&ShellInput { blur: look.blur, ..bare }, &view, m).prims
    }

    /// A frame each vblank while the field shakes.
    fn step(&mut self, now: Instant) -> bool {
        self.shown.is_some() && self.look.moving(now)
    }

    /// The caret's next turn while it blinks on a screen the user is at.
    fn next(&self, now: Instant) -> Option<Instant> {
        self.shown.as_ref().filter(|s| s.awake).and_then(|_| self.look.next_blink(now, self.motion))
    }
}

#[cfg(test)]
mod tests {
    // T53: the Mac draws the lock screen with the shell's own layout
    // (`nova_shell_ui::build_lock`) and runs its caret and its shake on its
    // own clock with the shell's own look (`nova_shell_ui::LockLook`): the
    // server sends what the screen shows and when the blink and the shake
    // started (a moment it numbers, `started`, and how long before it sent
    // the model, `ago_ms`), not how far they went. What the Mac draws in the
    // middle of a blink and of a shake is what the server draws then.
    //
    // The model is read as the wire carries it (by its names), so that a
    // field the protocol names otherwise fails the tests. The fields T53
    // adds to the protocol (`Model::Lock(LockModel)`): `size: (f32, f32)`,
    // `zone: RectF`, `users: [{name, initial}]`, `selected: u32`,
    // `typed: u32`, `checking: bool`, `message: Option<String>`,
    // `clock: String`, `date: String`, `buttons: [LockButton]` (`Sleep`,
    // `Reboot`, `PowerOff`, `SwitchUser`), `layout: String`, `caps: bool`,
    // `awake: bool`, `woke` and `shaken`: `Option<{started: u64, ago_ms: u64}>`.

    use super::*;
    use crate::local::testkit::Mono;
    use nova_remote_protocol::wire;
    use nova_shell_ui::{build_lock, LockButton, LockLook, LockUser, LockView, ShellInput};
    use nova_anim::RectF;
    use nova_theme::{Mode, Theme};
    use serde_json::{json, Value};
    use std::time::Duration;

    const SIZE: (f32, f32) = (1280.0, 800.0);
    const ZONE: RectF = RectF { x: 0.0, y: 0.0, w: 1280.0, h: 800.0 };

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn look(motion: bool) -> Look {
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        Look { theme, mode: Mode::Dark, blur: true, solid: false, motion, recolor: None }
    }

    /// The screen awake, nothing typed, as the server sends it, with the
    /// fields of `over` in place of these.
    fn sent(over: Value) -> Model {
        let mut lock = json!({
            "size": [SIZE.0, SIZE.1],
            "zone": { "x": ZONE.x, "y": ZONE.y, "w": ZONE.w, "h": ZONE.h },
            "users": [{ "name": "demo", "initial": "S" }],
            "selected": 0,
            "typed": 0,
            "checking": false,
            "message": null,
            "clock": "21:40",
            "date": "среда, 4 ноября",
            "buttons": ["Sleep", "Reboot", "PowerOff"],
            "layout": "RU",
            "caps": false,
            "awake": true,
            "woke": null,
            "shaken": null,
        });
        for (k, v) in over.as_object().unwrap() {
            lock[k] = v.clone();
        }
        let sent = json!({ "Lock": lock });
        let model = wire::decode::<Model>(&wire::encode(&sent).unwrap());
        assert!(model.is_ok(), "this build has no Model::Lock as the wire is to carry it: {:?}; sent {sent}", model.err());
        model.unwrap()
    }

    /// A moment the server numbers, `ago` before it sent the model.
    fn moment(started: u64, ago: u64) -> Value {
        json!({ "started": started, "ago_ms": ago })
    }

    /// What the server draws at `now` with its look `l`: as
    /// `render::locked` lays its screen out (the caret only while awake and
    /// nothing is being checked).
    #[derive(Clone, Copy)]
    struct Server {
        typed: usize,
        checking: bool,
        message: Option<&'static str>,
        awake: bool,
    }

    impl Default for Server {
        fn default() -> Self {
            Server { typed: 0, checking: false, message: None, awake: true }
        }
    }

    fn server(s: Server, l: &LockLook, now: Instant, motion: bool) -> Vec<Prim> {
        let look = look(motion);
        let users = [LockUser { name: "demo", initial: "S" }];
        let (shake, fade) = l.field(now, motion);
        let view = LockView {
            users: &users,
            selected: 0,
            typed: s.typed,
            checking: s.checking,
            message: s.message,
            clock: "21:40",
            date: "среда, 4 ноября",
            buttons: &[LockButton::Sleep, LockButton::Reboot, LockButton::PowerOff],
            layout: "RU",
            caps: false,
            caret: s.awake && !s.checking && l.caret(now, motion),
            shake,
            fade,
            awake: s.awake,
        };
        let bare = ShellInput::bare(SIZE, ZONE, &look.theme, look.mode, look.solid);
        build_lock(&ShellInput { blur: look.blur, ..bare }, &view, &mut Mono).prims
    }

    fn mac(d: &mut LocalLock, now: Instant, motion: bool) -> Vec<Prim> {
        d.prims(&look(motion), &mut Mono, &mut |_| None, now)
    }

    fn plate(prims: &[Prim], id: &str) -> Option<RectF> {
        prims.iter().find_map(|p| match p {
            Prim::Plate { id: i, rect, .. } if i == id => Some(*rect),
            _ => None,
        })
    }

    #[test]
    fn lock_screen_matches_server_at_rest_awake_and_checking() {
        let t0 = Instant::now();
        let still = LockLook::default();
        let cases = [
            ("at rest", json!({ "awake": false }), Server { awake: false, ..Server::default() }),
            ("awake", json!({}), Server::default()),
            ("typed", json!({ "typed": 3 }), Server { typed: 3, ..Server::default() }),
            (
                "checking",
                json!({ "typed": 3, "checking": true, "message": "Пароль не подошёл" }),
                Server { typed: 3, checking: true, message: Some("Пароль не подошёл"), ..Server::default() },
            ),
        ];
        for (name, over, s) in cases {
            let mut d = LocalLock::default();
            d.model(sent(over), t0);
            let drawn = mac(&mut d, t0, true);
            assert!(!drawn.is_empty(), "{name}: the Mac draws the lock screen");
            assert_eq!(drawn, server(s, &still, t0, true), "{name}: as the server draws it");
        }
    }

    #[test]
    fn lock_caret_blinks_on_the_macs_clock() {
        let t0 = Instant::now();
        let mut d = LocalLock::default();
        d.model(sent(json!({ "woke": moment(7, 0) })), t0);
        let mut l = LockLook::default();
        l.wake(t0);
        let lit = server(Server::default(), &l, t0 + ms(265), true);
        let off = server(Server::default(), &l, t0 + ms(795), true);
        assert!(plate(&lit, "lock-caret").is_some() && plate(&off, "lock-caret").is_none(), "the server's caret: lit at 265 ms, off mid-blink at 795 ms");
        assert_eq!(mac(&mut d, t0 + ms(265), true), lit, "lit in the first half, as the server's");
        assert_eq!(mac(&mut d, t0 + ms(795), true), off, "off in the middle of the second, as the server's");
        let checking = sent(json!({ "typed": 2, "checking": true, "woke": moment(7, 0) }));
        d.model(checking, t0);
        let drawn = mac(&mut d, t0 + ms(265), true);
        assert!(plate(&drawn, "lock-caret").is_none(), "no caret while the password is checked");
    }

    #[test]
    fn lock_field_shakes_on_the_macs_clock() {
        let t0 = Instant::now();
        let mut d = LocalLock::default();
        d.model(sent(json!({ "woke": moment(9, 0), "shaken": moment(9, 0) })), t0);
        let mut l = LockLook::default();
        l.shake(t0);
        let rest = plate(&server(Server::default(), &LockLook::default(), t0, true), "lock-field").unwrap();
        let mid = server(Server::default(), &l, t0 + ms(100), true);
        let swung = plate(&mid, "lock-field").unwrap();
        assert!((swung.x - rest.x).abs() > 1.0, "the server's field is off its place mid-shake: {} vs {}", swung.x, rest.x);
        assert_eq!(mac(&mut d, t0 + ms(100), true), mid, "the Mac's field swings as the server's");
        assert_eq!(plate(&mac(&mut d, t0 + ms(450), true), "lock-field"), Some(rest), "and is back in place after 450 ms");
    }

    #[test]
    fn lock_model_sent_again_keeps_the_macs_moments() {
        // The same `started` a frame later is the same blink and the same
        // shake: the Mac does not start them again.
        let t0 = Instant::now();
        let mut d = LocalLock::default();
        d.model(sent(json!({ "woke": moment(7, 0), "shaken": moment(7, 0) })), t0);
        d.model(sent(json!({ "woke": moment(7, 300), "shaken": moment(7, 300), "typed": 1 })), t0 + ms(300));
        let mut l = LockLook::default();
        l.shake(t0);
        let typed = Server { typed: 1, ..Server::default() };
        assert_eq!(mac(&mut d, t0 + ms(460), true), server(typed, &l, t0 + ms(460), true), "the shake is over at 450 ms from the first");
        assert_eq!(mac(&mut d, t0 + ms(795), true), server(typed, &l, t0 + ms(795), true), "the caret off mid-blink from the first");
        assert!(plate(&mac(&mut d, t0 + ms(795), true), "lock-caret").is_none(), "not lit again by the model sent again");
        // A second wrong password is another moment: it shakes again.
        d.model(sent(json!({ "woke": moment(11, 0), "shaken": moment(11, 0), "typed": 1 })), t0 + ms(600));
        assert!(d.step(t0 + ms(700)), "a new shake moves");
        let mut again = LockLook::default();
        again.shake(t0 + ms(600));
        assert_eq!(mac(&mut d, t0 + ms(700), true), server(typed, &again, t0 + ms(700), true), "from the new moment");
    }

    #[test]
    fn lock_joined_midway_goes_on_from_ago() {
        // A session that comes in 300 ms into a shake sees its last 150 ms.
        let t0 = Instant::now();
        let mut d = LocalLock::default();
        d.model(sent(json!({ "woke": moment(9, 300), "shaken": moment(9, 300) })), t0);
        let mut l = LockLook::default();
        l.shake(t0 - ms(300));
        assert_eq!(mac(&mut d, t0 + ms(50), true), server(Server::default(), &l, t0 + ms(50), true), "350 ms into it");
        assert!(l.moving(t0 + ms(50)) && d.step(t0 + ms(50)), "still shaking");
        assert!(!d.step(t0 + ms(160)), "over 450 ms after it started on the server");
    }

    #[test]
    fn lock_frames_only_while_shaking_and_at_the_carets_turns() {
        let t0 = Instant::now();
        let mut d = LocalLock::default();
        d.model(sent(json!({ "woke": moment(7, 0), "shaken": moment(7, 0) })), t0);
        mac(&mut d, t0, true);
        assert!(d.step(t0 + ms(100)), "a frame each vblank while the field shakes");
        assert!(!d.step(t0 + ms(460)), "none once it is still");
        assert_eq!(d.next(t0 + ms(460)), Some(t0 + ms(530)), "the next one at the caret's turn");
        assert_eq!(d.next(t0 + ms(600)), Some(t0 + ms(1_060)));
        assert_eq!(d.next(t0 + ms(30_000)), None, "after 30 s the caret stays lit: nothing is due");
        let mut resting = LocalLock::default();
        resting.model(sent(json!({ "awake": false, "woke": moment(7, 0) })), t0);
        mac(&mut resting, t0, true);
        assert_eq!(resting.next(t0 + ms(10)), None, "a resting screen has no caret to turn");
        let mut d = LocalLock::default();
        d.model(sent(json!({ "woke": moment(7, 0) })), t0);
        mac(&mut d, t0, false);
        assert_eq!(d.next(t0 + ms(10)), None, "no blinking with «Меньше движения»");
    }

    #[test]
    fn lock_with_less_motion_caret_lit_and_field_dims() {
        let t0 = Instant::now();
        let mut d = LocalLock::default();
        d.model(sent(json!({ "woke": moment(9, 0), "shaken": moment(9, 0) })), t0);
        let mut l = LockLook::default();
        l.shake(t0);
        let drawn = mac(&mut d, t0 + ms(225), false);
        let rest = plate(&server(Server::default(), &LockLook::default(), t0, false), "lock-field").unwrap();
        assert_eq!(plate(&drawn, "lock-field"), Some(rest), "the field stays in place");
        assert!(plate(&drawn, "lock-caret").is_some(), "the caret lit mid-blink");
        assert_eq!(drawn, server(Server::default(), &l, t0 + ms(225), false), "and dims as the server's");
        assert_eq!(mac(&mut d, t0 + ms(795), false), server(Server::default(), &l, t0 + ms(795), false));
    }

    // Audit 6 of «Remote Navision» (as T54b for the orb): the lock learns
    // that «Меньше движения» is off from the look the server sent, not from
    // its first layout: before it is first drawn, the caret's next turn is
    // the server's, not none as with less motion.
    #[test]
    fn before_it_is_first_drawn_the_caret_blinks_as_the_look_says() {
        use crate::local::Drawing;
        use nova_remote_protocol::scene::local::{Part, Slot};
        let t0 = Instant::now();
        let mut d = Drawing::default();
        d.look(look(true));
        d.frame(vec![sent(json!({ "woke": moment(1, 0) }))], &[Slot { part: Part::Lock, at: 0 }], t0);
        let want = LockLook::of(Some(t0), None).next_blink(t0, true);
        assert!(want.is_some(), "the check: the server's caret blinks then");
        assert_eq!(d.next(t0), want, "the caret's next turn, as the server's");
    }
}
