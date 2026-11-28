// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The client's keyboard, mouse and trackpad as the session's own: keys
//! and buttons by their evdev codes (the client mapped its platform's),
//! positions in logical points of the desktop. Each message becomes the
//! acts a device's events are ([`Act`]); the adapter does them by the
//! paths a device takes (`device_key`, `pointer_moved`, `pointer_button`,
//! `wheel`), so shortcuts, focus and the shell react as to a keyboard
//! plugged into the server. Times are the server's clock: the client's
//! says nothing to programs here.

use super::windows::Windows;
use crate::input::wheel::WheelEvent;
use nova_remote_protocol::{hello::Offers, input::Axis, surface::SurfaceId, Input, ScrollSource};
use smithay::{
    backend::input::{AxisSource, ButtonState, KeyState},
    input::keyboard::Keycode,
};

/// Evdev codes are 8 below XKB's.
const XKB_OFFSET: u32 = 8;
/// The last evdev key code (linux/input-event-codes.h `KEY_MAX`): a code
/// past it from the client is no key.
const KEY_MAX: u32 = 0x2ff;

/// One thing a device does.
#[derive(Debug, PartialEq)]
pub(super) enum Act {
    Key(Keycode, KeyState),
    /// The pointer to (x, y) on the desktop (clamped to the monitors by the doer).
    Move(f64, f64),
    Button(u32, ButtonState),
    Wheel(WheelEvent),
    /// Let go of every key held.
    ReleaseAll,
    /// The client's strip of desktops on its screen `screen` let go toward
    /// desktop `to`, from `origin` (in desktops): the server switches there
    /// without a strip of its own ([`desk_switch`]).
    Desk { screen: String, to: u32, origin: f32 },
    /// The client's screenshot overlay let go of `area` on its screen
    /// `screen`, in that screen's points (`Input::ShotArea`).
    ShotArea { screen: String, area: nova_anim::RectF },
    /// The client's keyboard types this language now ([`language_switch`]).
    Language(String),
}

/// What the server lets the client do beyond the plain input
/// (`Peer.offers`): the client's own strip of desktops, `Input::Desk`.
pub(super) const OFFERS: Offers = Offers { desk_input: true };

/// The monitor standing for the screen of a client's `Input::Desk`, as it is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DeskHere {
    /// The desktop it shows.
    pub shown: usize,
    /// How many desktops there are.
    pub count: usize,
    /// The lock hides the desktop.
    pub locked: bool,
}

/// The desktop the monitor standing for `screen` switches to on the
/// client's `Input::Desk{screen, to, ..}`; `here` is that monitor, `None`
/// for a screen the server shows on none. `None`: nothing switches — the
/// strip came back home, the lock hides the desktop, or the message was
/// wrong (warned).
pub(super) fn desk_switch(screen: &str, to: u32, here: Option<DeskHere>) -> Option<usize> {
    let Some(here) = here else {
        tracing::warn!(screen, to, "remote: the client's strip let go on a screen no monitor stands for; nothing switches");
        return None;
    };
    let Some(to) = usize::try_from(to).ok().filter(|&to| to < here.count) else {
        tracing::warn!(screen, to, count = here.count, "remote: the client's strip let go past the last desktop; nothing switches");
        return None;
    };
    // The lock hides the desktop: it stays, as with the touchpad here.
    (!here.locked && to != here.shown).then_some(to)
}

/// The layout the client's `Input::Language{lang}` switches to: the first
/// of the user's `layouts` that types `lang`, as a Ctrl+Shift or a click on
/// the badge would switch to it; the switcher then follows it as it does
/// those (it reads the layout in effect at every key). `None`: the one in
/// effect (`active`) is it already, or the user has none of that language
/// (journalled; nothing changes).
pub(super) fn language_switch(lang: &str, layouts: &[String], active: usize) -> Option<usize> {
    let Some(index) = crate::settings::layout_of_language(layouts, lang) else {
        tracing::debug!(lang, ?layouts, "remote: the client types a language the user has no layout of; the layout stays");
        return None;
    };
    (index != active).then_some(index)
}

/// What the client's `Visible{id, visible}` lets happen: (whether the
/// window may draw now, whether to copy it now). The feed's rules
/// ([`Windows::visible`]); and a window on a desktop no monitor shows
/// (`shown` false: the neighbour the client's strip brings in), which
/// hears no frame callbacks from any monitor, may draw whenever the client
/// shows it and nothing holds it ([`Windows::held`]).
pub(super) fn visible(windows: &mut Windows, id: SurfaceId, visible: bool, shown: bool) -> (bool, bool) {
    let (may_draw, start) = windows.visible(id, visible);
    let neighbour = !shown && visible && windows.knows(id) && !windows.held(id);
    (may_draw || neighbour, start)
}

/// The acts of `input`, at `time` (milliseconds of the server's clock).
pub(super) fn acts(input: Input, time: u32, mut act: impl FnMut(Act)) {
    match input {
        Input::Key { key, .. } if key.0 > KEY_MAX => {
            tracing::debug!(code = key.0, "remote: the client sent a key code past any evdev key; it is left out");
        }
        Input::Key { key, pressed, .. } => {
            act(Act::Key(Keycode::new(key.0 + XKB_OFFSET), if pressed { KeyState::Pressed } else { KeyState::Released }));
        }
        Input::Button { button, pressed, x, y, .. } => {
            // The press lands where it was made, even if the motion before
            // it was lost (motion goes as datagrams).
            act(Act::Move(x, y));
            act(Act::Button(button, if pressed { ButtonState::Pressed } else { ButtonState::Released }));
        }
        Input::Scroll { axis, amount, v120, source, stop, .. } => {
            let source = match source {
                ScrollSource::Wheel => AxisSource::Wheel,
                ScrollSource::Finger => AxisSource::Finger,
                ScrollSource::Continuous => AxisSource::Continuous,
            };
            let i = if axis == Axis::Horizontal { 0 } else { 1 };
            let mut e = WheelEvent { source, time, value: [0.0; 2], v120: [None; 2], stop: [false; 2], inverted: false };
            e.value[i] = amount;
            e.v120[i] = (v120 != 0).then_some(v120);
            e.stop[i] = stop;
            act(Act::Wheel(e));
        }
        // The client's window lost focus: what it held is let go here.
        Input::ReleaseAll => act(Act::ReleaseAll),
        Input::Desk { screen, to, origin } => act(Act::Desk { screen, to, origin }),
        Input::ShotArea { screen, area } => act(Act::ShotArea { screen, area }),
        Input::Language { lang } => act(Act::Language(lang)),
        // Not a device's: the daemon takes the list's scroll to the app.
        Input::ScrollAt { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_remote_protocol::input::Key;

    fn all(input: Input) -> Vec<Act> {
        let mut got = Vec::new();
        acts(input, 5, |a| got.push(a));
        got
    }

    #[test]
    fn keys_are_evdev_codes_and_presses_land_where_made() {
        assert_eq!(all(Input::Key { key: Key(30), pressed: true, time: 9 }), [Act::Key(Keycode::new(38), KeyState::Pressed)]);
        let press = all(Input::Button { button: 0x110, pressed: false, x: 10.5, y: 20.0, time: 9 });
        assert_eq!(press, [Act::Move(10.5, 20.0), Act::Button(0x110, ButtonState::Released)]);
    }

    #[test]
    fn a_key_code_past_evdev_is_no_key() {
        let last = all(Input::Key { key: Key(0x2ff), pressed: true, time: 9 });
        assert_eq!(last, [Act::Key(Keycode::new(0x2ff + 8), KeyState::Pressed)], "KEY_MAX is still a key");
        for code in [0x300, u32::MAX - 8, u32::MAX] {
            let got = std::panic::catch_unwind(|| all(Input::Key { key: Key(code), pressed: true, time: 9 }));
            assert!(got.is_ok(), "key code {code:#x} from the network panicked the input path");
            assert_eq!(got.unwrap(), [], "key code {code:#x} is no evdev key");
        }
    }

    #[test]
    fn a_scroll_moves_its_axis_only() {
        let got = all(Input::Scroll { axis: Axis::Horizontal, amount: -3.0, v120: 0, source: ScrollSource::Finger, stop: true, time: 9 });
        let [Act::Wheel(e)] = &got[..] else { panic!("{got:?}") };
        assert_eq!((e.value, e.v120, e.stop, e.source, e.time), ([-3.0, 0.0], [None, None], [true, false], AxisSource::Finger, 5));
    }

    /// `Input` of a build with the client's own scroll of an app's list
    /// and its own strip of desktops (T9), written through a mirror so
    /// that this test is the same before and after they are added.
    #[derive(Debug, serde::Serialize)]
    enum InputWithA {
        ScrollAt { surface: nova_remote_protocol::SurfaceId, key: String, offset: f32, serial: u32 },
        Desk { screen: String, to: u32, origin: f32 },
    }

    fn across(sent: &InputWithA) -> Input {
        use nova_remote_protocol::wire;
        wire::decode(&wire::encode(sent).unwrap()).unwrap_or_else(|e| panic!("this build reads {sent:?}: {e}"))
    }

    #[test]
    fn scroll_at_is_let_by() {
        let sent = InputWithA::ScrollAt { surface: nova_remote_protocol::SurfaceId(12), key: "files".into(), offset: 1234.5, serial: 8 };
        let got = all(across(&sent));
        // Not a device's act: the daemon takes ScrollAt to the app.
        assert!(got.is_empty(), "{sent:?} became {got:?}");
    }

    // ---- T33: the server half of the desktops' swipe ----

    /// The logs `f` writes, every level (as `settings::tests::capture_logs`).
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
        let subscriber = tracing_subscriber::fmt().with_writer(move || writer.clone()).with_ansi(false).with_max_level(tracing::Level::TRACE).finish();
        tracing::subscriber::with_default(subscriber, || {
            tracing::callsite::rebuild_interest_cache();
            f()
        });
        let out = buf.0.lock().unwrap().clone();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn the_logs_are_seen_even_of_a_callsite_reached_elsewhere_first() {
        // A parallel test with no subscriber reaches the callsite first.
        let emit = || tracing::warn!(screen = "built-in", "seen by the capturing thread");
        let said = logs(|| {
            std::thread::spawn(emit).join().unwrap();
            emit();
        });
        assert!(said.contains("WARN") && said.contains("built-in"), "{said}");
    }

    const HERE: DeskHere = DeskHere { shown: 1, count: 4, locked: false };

    #[test]
    fn desk_input_switches() {
        // The release of the client's strip is an act of the session, as it came.
        let sent = InputWithA::Desk { screen: "built-in".into(), to: 2, origin: 1.25 };
        let got = all(across(&sent));
        assert_eq!(got, [Act::Desk { screen: "built-in".into(), to: 2, origin: 1.25 }], "{sent:?}: the desktop switch of the client's strip");

        // The monitor of that screen shows the desktop the strip let go on.
        let mut switched = Vec::new();
        let said = logs(|| {
            switched = vec![
                desk_switch("built-in", 2, Some(HERE)),
                desk_switch("built-in", 0, Some(HERE)),
                desk_switch("built-in", 3, Some(HERE)),
            ];
        });
        assert_eq!(switched, [Some(2), Some(0), Some(3)], "to the desktop the client's strip let go on, either way, to the last");
        assert!(!said.contains("WARN"), "a right message is not warned: {said}");
    }

    #[test]
    fn desk_input_back_home_or_locked_switches_nothing_quietly() {
        let mut got = Vec::new();
        let said = logs(|| {
            // The strip came back to where it was: nothing to switch.
            got.push(desk_switch("built-in", 1, Some(HERE)));
            // The lock hides the desktop: it stays, as with the touchpad here.
            got.push(desk_switch("built-in", 2, Some(DeskHere { locked: true, ..HERE })));
        });
        assert_eq!(got, [None, None]);
        assert!(!said.contains("WARN"), "nothing wrong to warn of: {said}");
    }

    #[test]
    fn desk_input_wrong_is_warned_and_switches_nothing() {
        for (screen, to, here, what) in [
            ("built-in", 4, Some(HERE), "past the last desktop"),
            ("built-in", u32::MAX, Some(HERE), "far past the last desktop"),
            ("DELL U2720Q", 2, None, "a screen no monitor stands for"),
        ] {
            let mut got = Some(usize::MAX);
            let said = logs(|| got = desk_switch(screen, to, here));
            assert_eq!(got, None, "{what}: nothing switches");
            assert!(said.contains("WARN"), "{what}: warned, got {said:?}");
            assert!(said.contains(screen), "{what}: the warning names the screen {screen:?}, got {said:?}");
        }
    }

    #[test]
    fn desk_input_offered() {
        // The client sends `Input::Desk` only to a server that offers it.
        assert_eq!(OFFERS, Offers { desk_input: true });
    }

    // ---- The layout follows the client's language (`Input::Language`) ----

    fn us_ru() -> Vec<String> {
        vec!["us".into(), "ru".into()]
    }

    #[test]
    fn language_input_is_an_act() {
        /// `Input` of a build with the client's language, through a mirror.
        #[derive(Debug, serde::Serialize)]
        enum InputWithLanguage {
            Language { lang: String },
        }
        let sent = InputWithLanguage::Language { lang: "ru".into() };
        let input: Input = nova_remote_protocol::wire::decode(&nova_remote_protocol::wire::encode(&sent).unwrap()).unwrap();
        assert_eq!(all(input), [Act::Language("ru".into())]);
    }

    #[test]
    fn language_switches_to_the_users_layout_of_it() {
        let mut got = Vec::new();
        let said = logs(|| {
            got = vec![language_switch("ru", &us_ru(), 0), language_switch("en", &us_ru(), 1), language_switch("uk", &["us".into(), "ua".into()], 0)];
        });
        assert_eq!(got, [Some(1), Some(0), Some(1)], "Russian, English (xkb's «us»), Ukrainian (xkb's «ua»)");
        assert!(!said.contains("WARN"), "{said}");
        // The layout in effect is it already: nothing to switch.
        assert_eq!(language_switch("ru", &us_ru(), 1), None);
    }

    #[test]
    fn a_language_with_no_layout_changes_nothing_and_is_journalled() {
        for lang in ["de", "uk", "zh", ""] {
            let mut got = Some(usize::MAX);
            let said = logs(|| got = language_switch(lang, &us_ru(), 1));
            assert_eq!(got, None, "{lang:?}: the layout stays");
            assert!(said.contains("DEBUG") && said.contains("no layout of"), "{lang:?}: said in the journal, got {said:?}");
            assert!(!said.contains("WARN"), "{lang:?}: nothing wrong to warn of: {said}");
        }
    }

    /// The layout switcher's tracker for `layouts`, as `autolayout_ready` makes it.
    fn switcher(layouts: &[String]) -> nova_autolayout::Tracker {
        nova_autolayout::Tracker::new(layouts.iter().map(|c| nova_autolayout::language_of_xkb(c)).collect())
    }

    /// The keys of «ghbdtn» / «привет» (the same keys), typed in `layout`.
    fn privet(t: &mut nova_autolayout::Tracker, from: usize, to: usize, layout: u32) {
        let keys = [(34, 'g', 'п'), (35, 'h', 'р'), (48, 'b', 'и'), (32, 'd', 'в'), (20, 't', 'е'), (49, 'n', 'т')];
        for (code, lat, cyr) in keys[from..to].iter().copied() {
            t.key(nova_autolayout::Key { code, shift: false, chars: vec![Some(lat), Some(cyr)] }, layout);
        }
    }

    #[test]
    fn the_switcher_follows_the_layout_the_client_chose() {
        let layouts = us_ru();
        // Guard: the same keys in English are fixed to Russian.
        let mut t = switcher(&layouts);
        privet(&mut t, 0, 6, 0);
        assert_eq!(t.space(&|_| false).map(|p| p.layout), Some(1), "«ghbdtn» is «привет» typed in English");

        // The Mac switched to Russian: the word typed in it stays.
        let ru = language_switch("ru", &layouts, 0).expect("the user has Russian") as u32;
        let mut t = switcher(&layouts);
        privet(&mut t, 0, 6, ru);
        assert_eq!(t.space(&|_| false), None, "«привет» typed in the layout the client chose is right");

        // Switched in the middle of a word: what was not seen whole is not fixed.
        let mut t = switcher(&layouts);
        privet(&mut t, 0, 2, 0);
        privet(&mut t, 2, 6, ru);
        assert_eq!(t.space(&|_| false), None, "half a word in each layout");
    }

    const W: SurfaceId = SurfaceId(7);

    /// Windows with `W` attached, sent nothing yet: nothing holds it.
    fn attached() -> Windows {
        let mut w = Windows::default();
        w.attach([W]);
        assert!(!w.held(W));
        w
    }

    #[test]
    fn visible_releases_neighbour_windows() {
        // A window on the desktop next to the shown one hears no monitor's
        // frame callbacks: shown by the client's strip, it draws now.
        let mut w = attached();
        assert!(visible(&mut w, W, true, false).0, "the neighbour's window the client shows draws now");
        assert!(!w.held(W));

        // Held (a commit past what the daemon allows): it draws when that
        // is presented or allowed, not on `Visible`.
        let mut w = attached();
        w.allow(W, 1);
        w.committed(W);
        assert!(w.held(W), "the commit waiting for its copy is serial 1 = up_to 1");
        assert_eq!(visible(&mut w, W, true, false), (false, false), "held: no frame on Visible");
        assert!(w.allow(W, 2), "and the Allow lets it draw, as before");
    }

    #[test]
    fn visible_of_hidden_or_unknown_or_detached_releases_nothing() {
        // The client hides a neighbour's window again (the strip went home).
        let mut w = attached();
        assert_eq!(visible(&mut w, W, false, false), (false, false));
        assert!(w.held(W), "hidden: no frame callbacks");
        // Shown again later: it draws.
        assert!(visible(&mut w, W, true, false).0, "shown again by the client: draws now");

        // No client: nothing draws for nobody.
        let mut w = Windows::default();
        assert_eq!(visible(&mut w, W, true, false), (false, false), "no client attached");
        // A window the server does not have.
        let mut w = attached();
        assert_eq!(visible(&mut w, SurfaceId(99), true, false), (false, false), "an unknown window");
    }

    #[test]
    fn visible_on_a_shown_desktop_as_before() {
        // A window a monitor shows hears its frame callbacks there: the
        // client's `Visible` does what it did.
        let mut w = attached();
        assert_eq!(visible(&mut w, W, true, true), (false, false), "shown and never hidden: the monitor's frames reach it");
        assert_eq!(visible(&mut w, W, false, true), (false, false));
        assert!(w.held(W));
        assert!(visible(&mut w, W, true, true).0, "hidden, then shown: draws now, as before");
    }
}
