// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The conversation's microphone lost while it listened — the network
//! dropped (Wi‑Fi lost its access point for 24 s on 13.11 19:00, and the
//! engine took no audio for 10 s), the engine went away: talk stays on and
//! asks for the microphone again, after a pause that grows, until it
//! listens or [`GIVE_UP`] has passed. Before, the whole talk went off and
//! the user had to find that out and turn it on again. A microphone that
//! never started (no key, no device) still ends the talk at once: asking
//! again would not help.

use super::{Do, ListenState, Talk};
use std::time::{Duration, Instant};

/// The first pause before the microphone is asked for again. Why: a Wi‑Fi
/// roam or a short loss is back in seconds; asking at once only fails again
/// while the link is still down.
const FIRST: Duration = Duration::from_secs(1);
/// The longest pause between two asks. Why: each ask starts the microphone
/// and dials the engine (one connection, failing fast without a network),
/// so a few a minute cost nothing, and the talk is back within this much of
/// the network's return.
const LONGEST: Duration = Duration::from_secs(15);
/// How long the microphone is asked for before the talk ends with why.
/// Why: a router's restart or a roam to another access point takes a minute
/// or two; past five the network is gone for longer than a talk waits, and
/// the user is told, as before, to turn it on again.
const GIVE_UP: Duration = Duration::from_secs(5 * 60);

/// The microphone asked for again.
#[derive(Debug, Clone, Copy)]
pub(super) struct Again {
    /// When it was lost first.
    since: Instant,
    /// The next ask, and the pause before it.
    next: Instant,
    gap: Duration,
}

impl Talk {
    /// The microphone's session ended with `why` while talk is on.
    pub(super) fn mic_lost(&mut self, why: String, now: Instant) -> Vec<Do> {
        let listened = self.mic == ListenState::On || self.again.is_some();
        let gone = self.again.is_some_and(|a| now.saturating_duration_since(a.since) >= GIVE_UP);
        if !listened || gone {
            tracing::info!(%why, gave_up = gone, "talk: the microphone went: talk ends");
            return self.stop(Some(why));
        }
        let gap = self.again.map_or(FIRST, |a| (a.gap * 2).min(LONGEST));
        let since = self.again.map_or(now, |a| a.since);
        tracing::info!(%why, gap_ms = gap.as_millis() as u64, "talk: the microphone went: asked for again");
        self.again = Some(Again { since, next: now + gap, gap });
        self.mic = ListenState::Off;
        self.level = 0.0;
        // No phrase ends while the microphone is away, nor a voice on it (#1384).
        self.fresh_microphone();
        self.status = Some(crate::words::talk::mic_again(&why));
        self.resume(now)
    }

    /// The microphone listens again.
    pub(super) fn mic_back(&mut self) {
        if self.again.take().is_some() {
            tracing::info!("talk: the microphone is back");
            self.status = None;
        }
    }

    /// When the microphone is to be asked for again: the window wakes then.
    pub fn again_due(&self) -> Option<Instant> {
        self.again.filter(|_| self.on && self.mic == ListenState::Off).map(|a| a.next)
    }

    /// The pause is over: the microphone is asked for.
    pub fn again_tick(&mut self, now: Instant) -> Vec<Do> {
        if self.again_due().is_none_or(|due| now < due) {
            return Vec::new();
        }
        // Asked: no other ask until this one is answered (on, or lost again).
        self.mic = ListenState::Starting;
        // Paused («выключи микрофон»), it dozes from the first moment: the room is not the engine's to hear.
        vec![if self.held { Do::ListenDozing } else { Do::Listen }]
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::talking;
    use super::super::{Heard, Phase};
    use super::*;

    fn lost(why: &str) -> Heard {
        Heard::Listening { state: ListenState::Off, echo: None, reason: Some(why.into()) }
    }
    fn on() -> Heard {
        Heard::Listening { state: ListenState::On, echo: None, reason: None }
    }

    /// 13.11 19:00: the Wi‑Fi dropped for 24 s, the engine took no audio,
    /// the microphone's session ended — and the whole talk went off.
    #[test]
    fn a_microphone_lost_while_listening_is_asked_for_again_until_it_is_back() {
        let mut t = talking();
        let now = Instant::now();
        assert!(t.heard(&lost("Soniox не принимает звук: проверьте сеть"), false, now).is_empty(), "talk stays on");
        assert!(t.on() && t.status.as_deref().is_some_and(|s| s.contains("подключаю снова")));
        assert_eq!(t.phase(false), Phase::Starting);
        assert_eq!(t.again_due(), Some(now + FIRST));
        assert!(t.again_tick(now).is_empty(), "not yet");
        assert_eq!(t.again_tick(now + FIRST), [Do::Listen]);
        assert_eq!(t.again_due(), None, "asked: nothing to wake for until it answers");
        // Still no network: the next ask waits twice as long.
        let later = now + FIRST + Duration::from_millis(300);
        t.heard(&Heard::Listening { state: ListenState::Starting, echo: None, reason: None }, false, later);
        assert!(t.heard(&lost("Нет связи с Soniox: проверьте сеть"), false, later).is_empty());
        assert_eq!(t.again_due(), Some(later + FIRST * 2));
        t.again_tick(later + FIRST * 2);
        // The network is back.
        assert!(t.heard(&on(), false, later + FIRST * 3).is_empty());
        assert!(t.status.is_none() && t.again_due().is_none());
        assert_eq!(t.phase(false), Phase::Listening);
        // Lost again later: from the first pause again.
        let much_later = now + Duration::from_secs(600);
        t.heard(&lost("Soniox не принимает звук: проверьте сеть"), false, much_later);
        assert_eq!(t.again_due(), Some(much_later + FIRST));
    }

    #[test]
    fn the_pause_grows_to_its_longest_and_the_talk_ends_after_a_while() {
        let mut t = talking();
        let mut now = Instant::now();
        let start = now;
        t.heard(&lost("нет сети"), false, now);
        let mut gaps = Vec::new();
        while t.on() {
            let due = t.again_due().expect("asked again");
            gaps.push(due - now);
            now = due;
            assert_eq!(t.again_tick(now), [Do::Listen]);
            t.heard(&lost("нет сети"), false, now);
        }
        assert_eq!(gaps[..5], [FIRST, FIRST * 2, FIRST * 4, FIRST * 8, LONGEST]);
        assert!(gaps.iter().all(|g| *g <= LONGEST));
        assert!(now - start >= GIVE_UP && now - start < GIVE_UP + LONGEST, "ends after {:?}", now - start);
        assert_eq!(t.status.as_deref(), Some("нет сети"), "the talk ends with why");
    }

    /// Review 14.11: the network dropped while the microphone was paused;
    /// asked for again, it listened to the whole room.
    #[test]
    fn a_paused_microphone_asked_for_again_dozes() {
        let mut t = talking();
        let now = Instant::now();
        t.mic_off(now);
        t.heard(&lost("нет сети"), false, now);
        assert_eq!(t.again_tick(now + FIRST), [Do::ListenDozing]);
    }

    /// No key, no microphone: it never listened, asking again would not help.
    #[test]
    fn a_microphone_that_never_started_ends_the_talk_at_once() {
        let mut t = super::super::Talk::default();
        t.toggle(1_000);
        assert_eq!(t.heard(&lost("Нет ключа Soniox"), false, Instant::now()), [Do::Unlisten]);
        assert!(!t.on() && t.again_due().is_none());
    }
}
