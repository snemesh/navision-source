// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Звук печати системы» (Settings → Звуки): while a terminal types out a
//! program's output letter by letter (Settings → Терминал → «Печать по
//! буквам»), the system's own typing plays in step — `nova_sound::Sound::Output`, a
//! key of another tone than the user's, or what Settings reassigned it to.
//! The terminal session (`nova-keeper`) says when it starts and stops
//! typing (`term_typing`); the beat's timer runs only while one types, and
//! a session that stops saying so for [`LEASE`] is let go (its keeper died
//! mid-line). Nothing ticks while nothing types. The compositor's side
//! (the timer, the sound) is in `chrome/sounds.rs`.

use smithay::reexports::calloop::RegistrationToken;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// One key of the system's typing about every 60 ms, a little uneven as a
/// typist is: about sixteen a second, brisk but no buzz (a key sound is
/// over in under 10 ms).
const BEATS: [Duration; 4] = [Duration::from_millis(58), Duration::from_millis(66), Duration::from_millis(54), Duration::from_millis(70)];

/// A session says it types again every second while it does
/// (`nova-keeper`'s `serve/tell.rs`); one silent this long has stopped.
const LEASE: Duration = Duration::from_millis(2500);

/// Which terminal sessions type now, and the beat's timer while any does.
#[derive(Default)]
pub struct TypingOut {
    /// Session → when it is let go unless it says it types again.
    sessions: BTreeMap<u32, Instant>,
    pub(super) timer: Option<RegistrationToken>,
    beat: u32,
}

impl TypingOut {
    /// Session `session` types (`on`) or stopped, at `now`.
    pub(super) fn hear(&mut self, session: u32, on: bool, now: Instant) {
        if on {
            self.sessions.insert(session, now + LEASE);
        } else {
            self.sessions.remove(&session);
        }
    }

    /// Whether any session types at `now`; the silent ones are let go.
    pub(super) fn typing(&mut self, now: Instant) -> bool {
        self.sessions.retain(|_, until| *until > now);
        !self.sessions.is_empty()
    }

    /// The next beat's key variant (a few tones apart, as the keys of a
    /// word are), and how long until the one after.
    pub(super) fn next(&mut self) -> (u32, Duration) {
        let b = self.beat;
        self.beat = self.beat.wrapping_add(1);
        (b.wrapping_mul(5) % 16, BEATS[b as usize % BEATS.len()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_types_until_it_says_it_stopped_or_falls_silent() {
        let t0 = Instant::now();
        let mut t = TypingOut::default();
        assert!(!t.typing(t0));
        t.hear(4, true, t0);
        t.hear(7, true, t0);
        t.hear(4, false, t0);
        assert!(t.typing(t0), "7 still types");
        assert!(t.typing(t0 + LEASE - Duration::from_millis(1)));
        assert!(!t.typing(t0 + LEASE), "7 never said it stopped: let go");
        t.hear(7, true, t0 + Duration::from_secs(10));
        assert!(t.typing(t0 + Duration::from_secs(11)), "said again: types again");
    }

    #[test]
    fn the_beat_is_a_typist_s_and_its_keys_differ() {
        let mut t = TypingOut::default();
        let beats: Vec<(u32, Duration)> = (0..8).map(|_| t.next()).collect();
        assert!(beats.iter().all(|(_, d)| (Duration::from_millis(50)..=Duration::from_millis(75)).contains(d)), "{beats:?}");
        assert!(beats.windows(2).all(|w| w[0].0 != w[1].0), "no two keys in a row alike: {beats:?}");
        let per_second = 1.0 / (BEATS.iter().map(Duration::as_secs_f64).sum::<f64>() / BEATS.len() as f64);
        assert!((14.0..=20.0).contains(&per_second), "{per_second} a second");
    }
}
