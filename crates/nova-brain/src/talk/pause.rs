// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The microphone paused by the user and brought back: what [`Talk`]
//! does on «выключи микрофон» (a phrase of [`super::mic`], the agent's
//! [`nova_agent::PAUSE_MICROPHONE`]) and on «включи микрофон» or a click —
//! the speech stops, nothing heard is sent, the microphone dozes.

use super::{back, mic_off_said, Do, Talk};
use std::time::Instant;

impl Talk {
    /// The microphone is paused by the user.
    pub fn mic_paused(&self) -> bool {
        self.on && self.held
    }

    /// «Выключи микрофон»: the speech stops, nothing heard is sent or
    /// interrupts until [`Self::mic_on`], what the agent answers meanwhile
    /// stays in the chat; the microphone dozes. Said with a short «Не слушаю».
    pub fn mic_off(&mut self, now: Instant) -> Vec<Do> {
        if !self.on || self.held {
            return Vec::new();
        }
        // What of the answer the pause cuts off the agent is told was not heard.
        let mut out = self.unheard(now);
        out.extend(self.hush_all(now));
        self.mute();
        self.asked_unheard();
        self.held = true;
        self.fresh_microphone();
        self.say_whole(mic_off_said().to_string(), &mut out);
        out.push(Do::Doze(true));
        out
    }

    /// «Включи микрофон», or a click on the paused microphone: talk goes on
    /// as before («Слушаю»); what the agent said while it was paused is not
    /// read, what it says from now on is.
    pub fn mic_on(&mut self) -> Vec<Do> {
        let mut out = self.unhold();
        if !out.is_empty() {
            self.say_whole(back().to_string(), &mut out);
        }
        out
    }

    /// The pause is over, said nothing of.
    pub(super) fn unhold(&mut self) -> Vec<Do> {
        if !self.on || !self.held {
            return Vec::new();
        }
        self.held = false;
        self.muted_after = None;
        self.unheld_after = Some(self.last_seq);
        self.fresh_microphone();
        vec![Do::Doze(false)]
    }

    /// The microphone's session starts again in another mode: the voice
    /// service ends the old one without telling a voice on it ended, so a
    /// voice of the user's that was on is over (#1384) — else the next quick
    /// phrase is held back for «the user talks» and a voice with no words
    /// leaves the answer waiting. So is the phrase it was hearing: its end
    /// never comes either, and words still counted as heard would keep the
    /// next voice with none from ending a false interruption.
    pub(super) fn fresh_microphone(&mut self) {
        self.near = false;
        self.user_talking = false;
        self.heard_words = false;
        (self.heard_final, self.heard_mark) = (0, 0);
        self.forget_phrase();
        self.onset.forget();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Heard, ListenState, Phase};
    use super::*;

    /// #1384: the user's voice was on when the microphone dozed and woke:
    /// its end never comes from the old session; the new one starts quiet.
    #[test]
    fn a_voice_on_when_the_microphone_dozes_is_over_with_it() {
        let mut t = super::super::tests::talking();
        let now = Instant::now();
        t.heard(&Heard::Near(true), false, now);
        assert!(t.near && t.user_talking);
        t.mic_off(now);
        assert!(!t.near && !t.user_talking, "dozed: quiet");
        t.heard(&Heard::Near(true), false, now);
        t.mic_on();
        assert!(!t.near && !t.user_talking, "awake: quiet");
    }

    /// Review 13.11: words heard on the phone while the microphone was
    /// paused were still a phrase under way after the click that brought
    /// it back: a voice with no words over «Слушаю» paused it for good.
    #[test]
    fn a_phrase_under_way_when_the_microphone_comes_back_is_over() {
        use super::super::{SpeechEnd, Spoke};
        let mut t = super::super::tests::talking();
        let now = Instant::now();
        t.mic_off(now);
        t.spoke(1, &Spoke::Ended(SpeechEnd::Done), now);
        t.heard(&Heard::Hearing { text: "да, сейчас".into(), tail: "сейчас".into() }, false, now);
        let out = t.mic_on();
        let ticket = out.iter().find_map(|d| if let Do::Speak { ticket, .. } = d { Some(*ticket) } else { None }).expect("«Слушаю»");
        let later = now + std::time::Duration::from_secs(20);
        t.spoke(ticket, &Spoke::Started, later);
        assert_eq!(t.heard(&Heard::Near(true), false, later), [Do::Pause(vec![ticket])]);
        assert_eq!(t.heard(&Heard::Near(false), false, later), [Do::Resume(vec![ticket])], "a voice with no words: it goes on");
    }

    #[test]
    fn paused_and_back_once_each_and_only_in_talk() {
        let mut t = Talk::default();
        assert!(t.mic_off(Instant::now()).is_empty(), "no talk, no microphone to pause");
        t.toggle(0);
        t.heard(&Heard::Listening { state: ListenState::On, echo: None, reason: None }, false, Instant::now());
        assert!(t.mic_on().is_empty() && t.unhold().is_empty(), "not paused");
        let out = t.mic_off(Instant::now());
        assert_eq!(out.last(), Some(&Do::Doze(true)));
        assert!(out.iter().any(|d| matches!(d, Do::Speak { text, .. } if text == mic_off_said())));
        assert_eq!(t.phase(false), Phase::Held);
        assert!(t.mic_off(Instant::now()).is_empty(), "paused already");
        assert_eq!(t.unhold(), [Do::Doze(false)], "back, said nothing of");
        assert!(!t.mic_paused() && t.mic_on().is_empty());
        t.mic_off(Instant::now());
        let out = t.mic_on();
        assert_eq!(out[0], Do::Doze(false));
        assert!(out.iter().any(|d| matches!(d, Do::Speak { text, .. } if text == back())));
    }
}
