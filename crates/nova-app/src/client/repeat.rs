// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Key repeat by the compositor's event times, a repeat only after the
//! queue before it is read: a held key repeats, a released one never does.
//!
//! smithay-client-toolkit's repeat (`get_keyboard_with_repeat`) is a calloop
//! timer armed by the clock of the moment the press was read. An app starved
//! past the repeat delay (a loaded machine, #1227) wakes to a due timer and to
//! the socket holding the release, and the timer went first: «Говорииии».
//!
//! The same comes from a compositor starved past the delay: the release is
//! late from it, and the app's timer, on its own clock, does not wait for it.
//! Calloop reads the socket before its timers, so the starved app alone
//! does not type twice; the starved compositor does (`scripts/check-key-repeat`).
//!
//! Here a due timer does not type. It asks the compositor `wl_display.sync`
//! (as GTK does after a repeat) and waits for its `done`, twice: the
//! compositor answers in order, so a release it sent before an answer is
//! read and handled first. One answer is not enough: a compositor waking
//! from a stall answers the requests waiting for it and then plays the input
//! that waited too (`nova-comp`'s `after_dispatch`: dispatch, then the
//! tickers — the agent's hands among them — then one flush), so `done` comes
//! just before a release that was due long before it. The second sync goes
//! out after the first answer is read, and the compositor answers it in a
//! later wakeup, after all it had when the first one came. When the second
//! `done` finds the key still held, how many repeats it owes is counted on
//! the event clock from the press's `time` ([`owed`]), never ahead of the
//! compositor ([`EventClock`]); a starved app types one of them, not a
//! burst (GTK's deadline catch-up).
//!
//! Nothing ticks while no key is held: the timer is armed for the next
//! repeat's moment only, and only while a key that repeats is down.

use super::Client;
use smithay_client_toolkit::{
    reexports::{
        calloop::{
            timer::{TimeoutAction, Timer},
            RegistrationToken,
        },
        client::{
            protocol::wl_callback::{self, WlCallback},
            Connection, Dispatch, QueueHandle,
        },
    },
    seat::keyboard::{KeyEvent as XkbKeyEvent, RepeatInfo},
};
use std::time::{Duration, Instant};

/// The repeat of a held key: what is held, and the timer of its next repeat.
#[derive(Default)]
pub(super) struct KeyRepeat {
    core: Repeat<XkbKeyEvent>,
    timer: Option<RegistrationToken>,
}

/// The `wl_display.sync` a due repeat waits for: which press asked it.
/// (A `wl_callback` of the app's other kind is a frame's, sctk's own.)
pub(super) struct RepeatSync(u64);

impl Client {
    /// The compositor's rate and delay (or none).
    pub(super) fn repeat_info(&mut self, info: RepeatInfo) {
        match info {
            RepeatInfo::Repeat { rate, delay } => self.repeat.core.set(Some((delay, 1000 / rate.get().max(1)))),
            RepeatInfo::Disable => self.repeat.core.set(None),
        }
        self.follow_repeat();
    }

    /// A key went down: it repeats from its event time, unless it is a
    /// modifier. Any press ends the repeat of the key before.
    pub(super) fn repeat_press(&mut self, event: &XkbKeyEvent) {
        let repeats = !event.keysym.is_modifier_key();
        self.repeat.core.press(event.raw_code, event.time, Instant::now(), repeats.then(|| event.clone()));
        self.follow_repeat();
    }

    /// A key went up: its repeat ends, and so does the timer.
    pub(super) fn repeat_release(&mut self, event: &XkbKeyEvent) {
        self.repeat.core.release(event.raw_code, event.time, Instant::now());
        self.follow_repeat();
    }

    /// Focus left, the modifiers changed, the keyboard went: no repeat.
    pub(super) fn repeat_stop(&mut self) {
        self.repeat.core.stop();
        self.follow_repeat();
    }

    /// The timer for the next repeat, armed only while one may come.
    fn follow_repeat(&mut self) {
        if let Some(token) = self.repeat.timer.take() {
            self.handle.remove(token);
        }
        let Some(wait) = self.repeat.core.due_in(Instant::now()) else { return };
        let timer = Timer::from_duration(wait);
        match self.handle.insert_source(timer, |_, _, c: &mut Client| {
            c.repeat.timer = None;
            if let Some(press) = c.repeat.core.fire() {
                // Flushed by the Wayland source before the loop sleeps.
                c.conn.display().sync(&c.qh, RepeatSync(press));
            }
            TimeoutAction::Drop
        }) {
            Ok(token) => self.repeat.timer = Some(token),
            Err(err) => tracing::warn!(error = %err.error, "no key repeat timer; a held key types once"),
        }
    }
}

impl Dispatch<WlCallback, RepeatSync> for Client {
    fn event(c: &mut Self, _: &WlCallback, event: wl_callback::Event, sync: &RepeatSync, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_callback::Event::Done { .. } = event {
            // What the compositor sent before this answer is handled: a
            // release of the key is, and there is nothing to repeat.
            match c.repeat.core.synced(sync.0, Instant::now()) {
                Synced::Again(press) => {
                    c.conn.display().sync(&c.qh, RepeatSync(press));
                }
                Synced::Type(key) => c.key(key, true),
                Synced::Nothing => {}
            }
            c.follow_repeat();
        }
    }
}

/// How many repeats a key pressed at `pressed` and held until `until` owes,
/// on the event clock (ms, wrapping): none before `delay`, the first at
/// `delay`, then one each `interval`.
pub(super) fn owed(pressed: u32, until: u32, delay: u32, interval: u32) -> u32 {
    let held = until.wrapping_sub(pressed);
    // A moment before the press (wrapped far ahead) owes nothing.
    if held >= delay && held < u32::MAX / 2 {
        1 + (held - delay) / interval.max(1)
    } else {
        0
    }
}

/// The compositor's clock as the app can know it: the time of an event it
/// read, and how long ago it read it. Events are stamped before they are
/// read, so this is never ahead of the compositor: a repeat it calls due is.
#[derive(Clone, Copy)]
struct EventClock {
    time: u32,
    read: Instant,
}

impl EventClock {
    fn now(&self, now: Instant) -> u32 {
        let since = now.saturating_duration_since(self.read).as_millis();
        self.time.wrapping_add(since.min(u32::MAX as u128 / 2) as u32)
    }

    /// The later of two estimates: both are behind the compositor, the
    /// later one is nearer.
    fn heard(&mut self, time: u32, read: Instant) {
        if time.wrapping_sub(self.now(read)) < u32::MAX / 2 {
            *self = Self { time, read };
        }
    }
}

/// The held key: what it types, when it went down and what it has typed.
struct Held<K> {
    press: u64,
    code: u32,
    key: K,
    pressed: u32,
    sent: u32,
    /// A sync is out for this key's next repeat.
    asked: bool,
    /// Its first answer came, with the key still held: the second is out.
    answered: bool,
}

/// What an answer of the compositor leaves to do.
#[derive(Debug, PartialEq)]
enum Synced<K> {
    /// Nothing: the key is up, another one is down, or no repeat is owed yet.
    Nothing,
    /// The first answer: ask once more, for the compositor's next wakeup.
    Again(u64),
    /// The key, typed again.
    Type(K),
}

/// Key repeat without Wayland: presses, releases and the compositor's
/// answers in, when to wake and what to type out.
struct Repeat<K> {
    /// Delay and interval, ms; none: keys do not repeat.
    rate: Option<(u32, u32)>,
    held: Option<Held<K>>,
    clock: Option<EventClock>,
    presses: u64,
}

impl<K> Default for Repeat<K> {
    fn default() -> Self {
        Self { rate: None, held: None, clock: None, presses: 0 }
    }
}

impl<K: Clone> Repeat<K> {
    fn set(&mut self, rate: Option<(u32, u32)>) {
        self.rate = rate;
    }

    /// `code` went down at `time`, read at `read`; `key` is what it types
    /// again, none for a key that does not repeat.
    fn press(&mut self, code: u32, time: u32, read: Instant, key: Option<K>) {
        self.hear(time, read);
        self.presses += 1;
        self.held = key.map(|key| Held { press: self.presses, code, key, pressed: time, sent: 0, asked: false, answered: false });
    }

    fn release(&mut self, code: u32, time: u32, read: Instant) {
        self.hear(time, read);
        if self.held.as_ref().is_some_and(|h| h.code == code) {
            self.held = None;
        }
    }

    fn stop(&mut self) {
        self.held = None;
    }

    fn hear(&mut self, time: u32, read: Instant) {
        match &mut self.clock {
            Some(clock) => clock.heard(time, read),
            None => self.clock = Some(EventClock { time, read }),
        }
    }

    /// How long until the held key's next repeat is due; none while
    /// nothing is held, keys do not repeat or a sync is out.
    fn due_in(&self, now: Instant) -> Option<Duration> {
        let ((delay, interval), held, clock) = (self.rate?, self.held.as_ref()?, self.clock?);
        if held.asked {
            return None;
        }
        let due = held.pressed.wrapping_add(delay).wrapping_add(held.sent.saturating_mul(interval));
        let wait = due.wrapping_sub(clock.now(now));
        Some(Duration::from_millis(if wait < u32::MAX / 2 { wait.into() } else { 0 }))
    }

    /// The timer went off: the press to ask the compositor's sync for, if
    /// a key is still held and not already waiting for one.
    fn fire(&mut self) -> Option<u64> {
        self.rate?;
        let held = self.held.as_mut().filter(|h| !h.asked)?;
        held.asked = true;
        Some(held.press)
    }

    /// The compositor answered the sync of `press`, with all it sent before
    /// handled. The first answer asks again; the second gives the key to
    /// type again, if it is still held and owes one. One at most: a starved
    /// app catches up, it does not type a burst.
    fn synced(&mut self, press: u64, now: Instant) -> Synced<K> {
        let (Some((delay, interval)), Some(clock)) = (self.rate, self.clock) else { return Synced::Nothing };
        let Some(held) = self.held.as_mut().filter(|h| h.press == press && h.asked) else { return Synced::Nothing };
        if !std::mem::replace(&mut held.answered, true) {
            return Synced::Again(press);
        }
        (held.asked, held.answered) = (false, false);
        let owed = owed(held.pressed, clock.now(now), delay, interval);
        if owed <= held.sent {
            return Synced::Nothing;
        }
        held.sent = owed;
        Synced::Type(held.key.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: Option<(u32, u32)> = Some((300, 40));

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn repeat() -> Repeat<char> {
        let mut r = Repeat::default();
        r.set(RATE);
        r
    }

    #[test]
    fn owed_counts_from_the_press_on_the_event_clock() {
        assert_eq!(owed(1000, 1299, 300, 40), 0);
        assert_eq!(owed(1000, 1300, 300, 40), 1);
        assert_eq!(owed(1000, 1339, 300, 40), 1);
        assert_eq!(owed(1000, 1340, 300, 40), 2);
        assert_eq!(owed(u32::MAX - 100, 199, 300, 40), 1, "the clock wraps");
        assert_eq!(owed(1000, 900, 300, 40), 0, "before the press");
    }

    /// Both answers of the compositor, the key held through them.
    fn answered(r: &mut Repeat<char>, press: u64, now: Instant) -> Synced<char> {
        assert_eq!(r.synced(press, now), Synced::Again(press), "the first answer asks again");
        r.synced(press, now)
    }

    #[test]
    fn a_release_sent_before_the_delay_but_read_after_it_types_nothing() {
        // #1227: pressed at 0, released at 100, the app starved for 600 ms.
        assert_eq!(owed(0, 100, 300, 40), 0);
        let t = Instant::now();
        let mut r = repeat();
        r.press(30, 0, t, Some('и'));
        assert_eq!(r.due_in(t), Some(ms(300)));
        // Starved: the timer goes off with the release waiting; it only asks.
        let press = r.fire().expect("a held key asks for a sync");
        assert_eq!(r.due_in(t + ms(600)), None, "no timer while the sync is out");
        // The compositor answers in order: the release comes before `done`.
        r.release(30, 100, t + ms(600));
        assert_eq!(r.synced(press, t + ms(600)), Synced::Nothing);
        assert_eq!(r.due_in(t + ms(600)), None, "nothing ticks after the release");
    }

    #[test]
    fn a_release_just_after_the_first_answer_types_nothing() {
        // A compositor waking from a stall answers the sync, then plays the
        // release that waited, and sends both at once: `done` first.
        let t = Instant::now();
        let mut r = repeat();
        r.press(30, 0, t, Some('и'));
        let press = r.fire().unwrap();
        assert_eq!(r.synced(press, t + ms(600)), Synced::Again(press));
        r.release(30, 450, t + ms(600));
        assert_eq!(r.synced(press, t + ms(601)), Synced::Nothing, "the second answer finds it up");
        assert_eq!(r.due_in(t + ms(601)), None);
    }

    #[test]
    fn a_held_key_repeats_after_the_delay_then_at_the_rate() {
        let t = Instant::now();
        let mut r = repeat();
        r.press(30, 5000, t, Some('a'));
        let press = r.fire().unwrap();
        assert_eq!(r.fire(), None, "one sync at a time");
        assert_eq!(answered(&mut r, press, t + ms(300)), Synced::Type('a'));
        assert_eq!(r.due_in(t + ms(300)), Some(ms(40)));
        let press = r.fire().unwrap();
        assert_eq!(answered(&mut r, press, t + ms(340)), Synced::Type('a'));
        // An early answer (the timer woke before the event clock got there)
        // types nothing and waits again.
        let press = r.fire().unwrap();
        assert_eq!(answered(&mut r, press, t + ms(360)), Synced::Nothing);
        assert_eq!(r.due_in(t + ms(360)), Some(ms(20)));
    }

    #[test]
    fn a_starved_app_types_one_repeat_not_a_burst() {
        let t = Instant::now();
        let mut r = repeat();
        r.press(30, 0, t, Some('a'));
        let press = r.fire().unwrap();
        assert_eq!(answered(&mut r, press, t + ms(1300)), Synced::Type('a'));
        assert_eq!(r.due_in(t + ms(1300)), Some(ms(40)), "the next one a full interval on");
    }

    #[test]
    fn a_press_read_late_counts_from_the_compositors_clock() {
        let t = Instant::now();
        let mut r = repeat();
        r.press(30, 1000, t, Some('a'));
        // Another key's release, stamped 400 ms after the press, read 50 ms
        // after it: the compositor is at least at 1400 then.
        r.release(31, 1400, t + ms(50));
        assert_eq!(r.due_in(t + ms(50)), Some(ms(0)), "the repeat is due already");
    }

    #[test]
    fn modifiers_others_and_a_stale_answer_do_not_repeat() {
        let t = Instant::now();
        let mut r = repeat();
        r.press(42, 0, t, None);
        assert_eq!((r.due_in(t), r.fire()), (None, None), "a modifier does not repeat");
        r.press(30, 0, t, Some('a'));
        let first = r.fire().unwrap();
        r.press(31, 10, t + ms(10), Some('b'));
        assert_eq!(r.synced(first, t + ms(400)), Synced::Nothing, "the answer was for the key before");
        r.release(30, 20, t + ms(20));
        assert!(r.due_in(t + ms(20)).is_some(), "another key's release keeps it held");
        r.stop();
        assert_eq!(r.due_in(t + ms(20)), None);
        let mut off = Repeat::default();
        off.press(30, 0, t, Some('a'));
        assert_eq!((off.due_in(t), off.fire()), (None, None), "the compositor turned repeat off");
    }
}
