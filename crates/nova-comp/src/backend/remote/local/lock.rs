// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The lock screen (`Part::Lock`), for a client that draws it itself: what
//! NovaOS's own lock screen shows (never the typed text: only how many
//! characters) and when the caret's blink and the last shake started, as
//! moments numbered ([`serial`]) with how long before the frame they
//! happened, so that the client runs them on its own clock with the
//! shell's look. The whole of the locked frame's scene is the lock screen
//! (`render::locked`): its part is all of it.

use super::port::Shell;
use super::{serial, PartNow};
use nova_anim::RectF;
use nova_core::OutputId;
use nova_remote_protocol::scene::local::lock::{LockButton as WireButton, LockModel, LockMoment, LockUser};
use nova_remote_protocol::scene::local::Model;
use nova_shell_ui::{LockButton, LockView, Scene};
use std::time::Instant;

/// What the compositor has of a screen's lock screen: the screen as it
/// draws it now (`render::locked`), the screen's size and its zone, and
/// when the caret's blink and the last shake started
/// (`nova_shell_ui::LockLook::{woke, shaken}`).
pub(in crate::backend::remote) struct LockNow<'a> {
    pub view: LockView<'a>,
    pub size: (f32, f32),
    pub zone: RectF,
    pub woke: Option<Instant>,
    pub shaken: Option<Instant>,
}

/// The lock screen of `output`, while NovaOS's own shows there.
pub(super) fn gather(shell: &dyn Shell, output: OutputId, scene: &Scene) -> Option<PartNow> {
    let mut part = None;
    shell.lock(output, &mut |now| part = Some(self::part(now, scene, Instant::now(), &serial)));
    part
}

/// The wire's lock screen of `now`, gathered at `at`: what it shows, and
/// its moments as `moment` numbers them, so it does not change while the
/// caret blinks or the field shakes; how long before `at` they happened,
/// for a session that comes in on them (the model's equality leaves that out).
pub(super) fn model(now: &LockNow<'_>, at: Instant, moment: &dyn Fn(Instant) -> u64) -> Model {
    let told = |t: Instant| LockMoment { started: moment(t), ago_ms: at.saturating_duration_since(t).as_millis() as u64 };
    let v = &now.view;
    Model::Lock(Box::new(LockModel {
        size: now.size,
        zone: now.zone,
        users: v.users.iter().map(|u| LockUser { name: u.name.to_owned(), initial: u.initial.to_owned() }).collect(),
        selected: v.selected as u32,
        typed: v.typed as u32,
        checking: v.checking,
        message: v.message.map(str::to_owned),
        clock: v.clock.to_owned(),
        date: v.date.to_owned(),
        buttons: v.buttons.iter().copied().map(button).collect(),
        layout: v.layout.to_owned(),
        caps: v.caps,
        awake: v.awake,
        woke: now.woke.map(told),
        shaken: now.shaken.map(told),
    }))
}

/// The lock screen of `scene` (the whole of it: `render::locked` lays out
/// nothing else) as the part the client draws.
pub(super) fn part(now: &LockNow<'_>, scene: &Scene, at: Instant, moment: &dyn Fn(Instant) -> u64) -> PartNow {
    PartNow { span: 0..scene.prims.len(), model: model(now, at, moment), pictures: Vec::new() }
}

fn button(button: LockButton) -> WireButton {
    match button {
        LockButton::Sleep => WireButton::Sleep,
        LockButton::Reboot => WireButton::Reboot,
        LockButton::PowerOff => WireButton::PowerOff,
        LockButton::SwitchUser => WireButton::SwitchUser,
    }
}

#[cfg(test)]
mod tests {
    // T53: for a client that draws the lock screen itself, the server sends
    // what the screen shows and when the caret's blink and the last shake
    // started (a moment it numbers, `started`, and how long before `at`,
    // `ago_ms`), not the caret or the field's push: the Mac runs them on its
    // own clock with the shell's look, and the model does not change while
    // the caret blinks or the field shakes. The screen's prims leave the
    // frame for that client; an older client gets them as before.
    //
    // The model is read as the wire carries it (by its names), so that a
    // field the protocol names otherwise fails the tests. The fields T53
    // adds to the protocol (`Model::Lock(LockModel)`): `size`, `zone`,
    // `users: [{name, initial}]`, `selected`, `typed`, `checking`,
    // `message`, `clock`, `date`, `buttons` (`Sleep`, `Reboot`, `PowerOff`,
    // `SwitchUser`), `layout`, `caps`, `awake`, `woke` and `shaken`:
    // `Option<{started: u64, ago_ms: u64}>`; the model's equality does not
    // look at `ago_ms`.

    use super::super::{parts, Kept, LocalNow};
    use super::*;
    use nova_paint::{Measure, Prim, TextStyle};
    use nova_remote_protocol::blob::BlobId;
    use nova_remote_protocol::scene::local::{Draws, Part, Slot};
    use nova_shell_ui::{build_lock, LockButton, LockUser, ShellInput};
    use nova_theme::{Mode, Theme};
    use serde_json::{json, Value};
    use std::time::Duration;

    const SIZE: (f32, f32) = (1280.0, 800.0);
    const ZONE: RectF = RectF { x: 0.0, y: 0.0, w: 1280.0, h: 800.0 };
    const USERS: [LockUser<'static>; 1] = [LockUser { name: "demo", initial: "S" }];
    const BUTTONS: [LockButton; 3] = [LockButton::Sleep, LockButton::Reboot, LockButton::PowerOff];

    /// Text as wide as its letters.
    struct Mono;

    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.5
        }
    }

    fn theme() -> Theme {
        Theme::load(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.json")).unwrap()
    }

    /// The tests' clock: a moment as nanoseconds since `t0`, from 1.
    fn clock(t0: Instant) -> impl Fn(Instant) -> u64 {
        move |at| at.saturating_duration_since(t0).as_nanos() as u64 + 1
    }

    fn ms(t: Instant, ms: u64) -> Instant {
        t + Duration::from_millis(ms)
    }

    /// The screen awake with `typed` dots, the caret lit or not and the
    /// field pushed `shake`, as the server draws it.
    fn view(typed: usize, caret: bool, shake: f32) -> LockView<'static> {
        LockView {
            users: &USERS,
            selected: 0,
            typed,
            checking: false,
            message: None,
            clock: "21:40",
            date: "среда, 4 ноября",
            buttons: &BUTTONS,
            layout: "RU",
            caps: false,
            caret,
            shake,
            fade: 1.0,
            awake: true,
        }
    }

    fn now(view: LockView<'static>, woke: Option<Instant>, shaken: Option<Instant>) -> LockNow<'static> {
        LockNow { view, size: SIZE, zone: ZONE, woke, shaken }
    }

    /// The model's lock screen as the wire carries it.
    fn sent(model: &Model) -> Value {
        let value: Value = serde_json::to_value(model).unwrap();
        let lock = value.get("Lock").cloned();
        assert!(lock.is_some(), "the model is the lock screen's (Model::Lock): {value}");
        lock.unwrap()
    }

    fn texts(prims: &[&Prim]) -> Vec<String> {
        prims.iter().filter_map(|p| match p { Prim::Text { text, .. } => Some(text.clone()), _ => None }).collect()
    }

    #[test]
    fn lock_model_carries_what_the_screen_shows() {
        let t0 = Instant::now();
        let v = LockView { message: Some("Пароль не подошёл"), caps: true, ..view(4, true, 0.0) };
        let lock = sent(&model(&now(v, Some(ms(t0, 50)), Some(ms(t0, 50))), ms(t0, 150), &clock(t0)));
        assert_eq!(lock["size"], json!([1280.0, 800.0]), "{lock}");
        assert_eq!(lock["zone"], json!({ "x": 0.0, "y": 0.0, "w": 1280.0, "h": 800.0 }), "{lock}");
        assert_eq!(lock["users"], json!([{ "name": "demo", "initial": "S" }]), "{lock}");
        assert_eq!((&lock["selected"], &lock["typed"], &lock["checking"]), (&json!(0), &json!(4), &json!(false)), "{lock}");
        assert_eq!(lock["message"], json!("Пароль не подошёл"), "{lock}");
        assert_eq!((&lock["clock"], &lock["date"]), (&json!("21:40"), &json!("среда, 4 ноября")), "{lock}");
        assert_eq!(lock["buttons"], json!(["Sleep", "Reboot", "PowerOff"]), "{lock}");
        assert_eq!((&lock["layout"], &lock["caps"], &lock["awake"]), (&json!("RU"), &json!(true), &json!(true)), "{lock}");
        let started = clock(t0)(ms(t0, 50));
        assert_eq!(lock["woke"], json!({ "started": started, "ago_ms": 100 }), "the blink's start, 100 ms before it was gathered");
        assert_eq!(lock["shaken"], json!({ "started": started, "ago_ms": 100 }), "the shake's start, 100 ms before it was gathered");
        for drawn in ["caret", "shake", "fade"] {
            assert!(lock.get(drawn).is_none(), "the Mac draws {drawn} on its own clock, the model has none: {lock}");
        }
        let still = sent(&model(&now(view(0, true, 0.0), None, None), ms(t0, 150), &clock(t0)));
        assert_eq!((&still["woke"], &still["shaken"]), (&Value::Null, &Value::Null), "no key yet, no wrong password: {still}");
    }

    #[test]
    fn lock_model_same_while_the_caret_blinks_and_the_field_shakes() {
        // The server's screen moves from frame to frame (the caret turns,
        // the field swings); what it sends does not.
        let t0 = Instant::now();
        let (woke, shaken) = (Some(t0), Some(t0));
        let at = |t: u64, caret: bool, shake: f32| model(&now(view(2, caret, shake), woke, shaken), ms(t0, t), &clock(t0));
        let first = at(100, true, -7.0);
        assert_eq!(sent(&first)["woke"]["ago_ms"], json!(100), "{}", sent(&first));
        let later = at(795, false, 0.0);
        assert_eq!(sent(&later)["shaken"]["ago_ms"], json!(795), "{}", sent(&later));
        let scene = build_lock(&ShellInput::bare(SIZE, ZONE, &theme(), Mode::Dark, false), &view(2, true, -7.0), &mut Mono);
        let lock = Draws { lock: true, ..Draws::default() };
        let part = |m: Model| PartNow { span: 0..scene.prims.len(), model: m, pictures: Vec::new() };
        let out = parts(&LocalNow { draws: lock, parts: vec![part(first)], ..LocalNow::default() }, &Kept::default(), &mut |_| BlobId::of(&[]));
        assert_eq!(out.models.len(), 1, "the first goes");
        let mut kept = Kept::default();
        out.keep(&mut kept);
        let again = parts(&LocalNow { draws: lock, parts: vec![part(later.clone())], ..LocalNow::default() }, &kept, &mut |_| BlobId::of(&[]));
        assert!(again.models.is_empty(), "the same blink and shake 695 ms later are no news: {:?}", again.models);
        // A second wrong password is another shake: it goes.
        let shaken_again = model(&now(view(2, true, 7.0), Some(ms(t0, 900)), Some(ms(t0, 900))), ms(t0, 950), &clock(t0));
        assert_ne!(sent(&shaken_again)["shaken"]["started"], sent(&later)["shaken"]["started"], "another moment");
        let news = parts(&LocalNow { draws: lock, parts: vec![part(shaken_again)], ..LocalNow::default() }, &kept, &mut |_| BlobId::of(&[]));
        assert_eq!(news.models.len(), 1, "a new shake is news");
    }

    #[test]
    fn lock_client_that_draws_it_gets_no_lock_screen_in_its_frame() {
        let t0 = Instant::now();
        let v = view(4, true, 0.0);
        let scene = build_lock(&ShellInput::bare(SIZE, ZONE, &theme(), Mode::Dark, false), &v, &mut Mono);
        let gathered = part(&now(v, Some(t0), None), &scene, ms(t0, 10), &clock(t0));
        assert_eq!(gathered.span, 0..scene.prims.len(), "the whole of the lock screen's scene is the part");
        assert_eq!(gathered.model.part(), Part::Lock);
        let asked = LocalNow { draws: Draws { lock: true, ..Draws::default() }, parts: vec![gathered.clone()], ..LocalNow::default() };
        let out = parts(&asked, &Kept::default(), &mut |_| BlobId::of(&[]));
        assert_eq!(out.slots, [Slot { part: Part::Lock, at: 0 }], "the client's screen goes where the server's was");
        assert_eq!(out.models.len(), 1, "with its model");
        let left: Vec<&Prim> = scene.prims.iter().enumerate().filter(|(i, _)| !out.skips(*i)).map(|(_, p)| p).collect();
        assert!(left.is_empty(), "no prim of the lock screen in the frame: {:?}", texts(&left));
        // A client that did not ask sees the server's screen, as before.
        let old = LocalNow { draws: Draws::default(), parts: vec![gathered], ..LocalNow::default() };
        let out = parts(&old, &Kept::default(), &mut |_| BlobId::of(&[]));
        assert!(out.slots.is_empty() && out.skips.is_empty() && out.models.is_empty(), "an older client: the server's screen");
        let all: Vec<&Prim> = scene.prims.iter().collect();
        assert!(texts(&all).iter().any(|t| t == "21:40"), "the time is in its frame");
    }
}
