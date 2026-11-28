// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether the phrase under way began before the question read aloud was
//! heard to its end — told by the order of events, not by the clock.
//!
//! A yes answers a question read aloud only when it was begun after the
//! reading ended ([`super::consent`]). That was once `phrase began >=
//! reading ended`, both [`Instant`](std::time::Instant)s, and it let a
//! «да» begun over the reading allow the card twice over:
//!
//! - the voice is the machine's own (local VAD), the words come later from
//!   the cloud: a «да» whose voice ended before its words came was
//!   forgotten as a voice that said nothing, and its words, arriving after
//!   the reading's end, counted as begun «now» (#1584);
//! - the window takes the voice's events in batches with one clock: the
//!   voice begun and the reading ended in one batch were the same instant,
//!   and «not earlier» held (#1585).
//!
//! One clock reading stood for two things — the echo's bookkeeping, which
//! may forget a wordless voice, and the order consent needs, which must
//! not. So the order is kept here, apart, and never by time: a phrase is
//! *open* from the first voice or words of it until the phrase itself
//! comes, whatever the voice did in between; the question heard whole
//! while one is open marks it *begun before*, and that phrase — whenever
//! its words come — answers nothing.
//!
//! The mark does not stick past its phrase. A voice that said nothing over
//! the reading (a cough) and the user silent after it leave the phrase
//! open; a voice begun after the reading's end with no words heard yet is
//! a phrase of its own and clears the mark: their «да» then answers. Words
//! heard before it (an interim) keep the mark: they are in the phrase that
//! comes. What the order cannot tell — the recogniser gives no times of the
//! audio — is words of the coughed-over voice not even begun to come before
//! the new voice: they would ride in a phrase the user did begin after the
//! whole question, which is the rule. A voice told apart from the speakers'
//! echo only by its words (no canceller, within the echo's tail) begins
//! nothing of its own and clears nothing: a yes that follows it has the
//! question read again, the safe side.

/// The order of the phrase under way and the question read aloud.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Onset {
    /// A voice or words came since the last phrase: one is under way, its
    /// words may still come.
    open: bool,
    /// The phrase under way began before the question was heard whole.
    before: bool,
}

impl Onset {
    /// A voice began. `anew`: it is the user's, and no words of the phrase
    /// under way were heard yet — it begins a phrase of its own.
    pub(super) fn voice(&mut self, anew: bool) {
        if anew {
            self.before = false;
        }
        self.open = true;
    }

    /// Words of the phrase under way were heard.
    pub(super) fn words(&mut self) {
        self.open = true;
    }

    /// The question read aloud was heard to its end: the phrase under way,
    /// if any, began over it.
    pub(super) fn question_whole(&mut self) {
        self.before = self.open;
    }

    /// A phrase came: whether it began before the question was heard whole.
    /// It closes the phrase, and the next starts clean.
    pub(super) fn phrase(&mut self) -> bool {
        std::mem::take(self).before
    }

    /// A fresh microphone: no words of what it heard before can come.
    pub(super) fn forget(&mut self) {
        *self = Onset::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phrase_open_when_the_question_ends_began_before_it() {
        let mut o = Onset::default();
        o.voice(true);
        o.question_whole();
        assert!(o.phrase(), "begun over the reading");
        assert!(!o.phrase(), "the next phrase starts clean");
    }

    #[test]
    fn a_wordless_voice_keeps_the_phrase_open_until_a_new_voice() {
        // #1584: the voice ended before its words came.
        let mut o = Onset::default();
        o.voice(true);
        o.question_whole();
        assert!(o.phrase(), "its late words answer nothing");
        // A cough over the reading, then a phrase of its own after it.
        let mut o = Onset::default();
        o.voice(true);
        o.question_whole();
        o.voice(true);
        assert!(!o.phrase(), "a voice begun after the end begins anew");
    }

    #[test]
    fn words_already_heard_or_a_voice_not_the_users_begin_nothing_anew() {
        let mut o = Onset::default();
        o.voice(true);
        o.words();
        o.question_whole();
        o.voice(false);
        assert!(o.phrase(), "the words heard over the reading are in this phrase");
        let mut o = Onset::default();
        o.words();
        o.question_whole();
        assert!(o.phrase(), "words alone open a phrase too");
    }

    #[test]
    fn nothing_under_way_and_a_fresh_microphone_leave_no_mark() {
        let mut o = Onset::default();
        o.question_whole();
        assert!(!o.phrase());
        o.voice(true);
        o.forget();
        o.question_whole();
        assert!(!o.phrase());
    }
}
