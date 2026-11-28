// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The text of one recognition, from what its engine says ([`Heard`]):
//! committed words only grow, the tail is replaced each time, and each
//! closed phrase can be taken out as an utterance — the text starts again
//! after it, so a conversation of hours holds only the phrase being heard.
//! The same for every engine; the engine's own markers stay in its adapter.

use super::{Heard, Word};

#[derive(Default)]
pub struct Transcript {
    /// Everything committed since the last phrase taken ([`Transcript::phrase`]), as typed.
    pub final_text: String,
    pub tail: String,
}

fn join(words: &[Word]) -> String {
    words.iter().map(|w| w.text.as_str()).collect()
}

impl Transcript {
    /// Takes in `heard`: true when the text shown changed.
    pub fn apply(&mut self, heard: &Heard) -> bool {
        let before = self.final_text.len();
        self.final_text.push_str(&join(&heard.words));
        let tail = join(&heard.tail);
        let changed = self.final_text.len() != before || tail != self.tail;
        self.tail = tail;
        changed
    }

    /// The phrase committed since the last one, if it holds any words,
    /// taken out: the text starts again from nothing (the tail stays).
    pub fn phrase(&mut self) -> Option<String> {
        let phrase = std::mem::take(&mut self.final_text).trim().to_owned();
        Some(phrase).filter(|p| !p.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn committed_words_only_grow_and_the_tail_is_replaced() {
        let mut t = Transcript::default();
        assert!(t.apply(&Heard::says("Привет", " м")));
        assert_eq!((t.final_text.as_str(), t.tail.as_str()), ("Привет", " м"));
        assert!(t.apply(&Heard::says(" мир", "")));
        assert_eq!((t.final_text.as_str(), t.tail.as_str()), ("Привет мир", ""));
        assert!(t.apply(&Heard::says("", "!")));
        assert_eq!(t.final_text, "Привет мир");
        assert!(t.apply(&Heard::says("!", "")));
        assert_eq!(t.final_text, "Привет мир!");
    }

    #[test]
    fn nothing_new_is_no_change() {
        let mut t = Transcript::default();
        assert!(!t.apply(&Heard::default()));
        t.apply(&Heard::says("А", " б"));
        assert!(!t.apply(&Heard::says("", " б")));
        assert!(!t.apply(&Heard { phrase_end: true, ..Heard::says("", " б") }));
        assert_eq!(t.final_text, "А");
    }

    #[test]
    fn each_phrase_is_taken_once_and_the_text_starts_again() {
        let mut t = Transcript::default();
        t.apply(&Heard::says("Который", " час"));
        t.apply(&Heard::says(" час?", " Сто"));
        assert_eq!(t.phrase().as_deref(), Some("Который час?"));
        assert_eq!((t.final_text.as_str(), t.tail.as_str()), ("", " Сто"), "only what comes after it is kept");
        assert_eq!(t.phrase(), None, "a finalize with nothing new said is no phrase");
        t.apply(&Heard::says(" Стоп.", ""));
        assert_eq!(t.final_text, " Стоп.");
        assert_eq!(t.phrase().as_deref(), Some("Стоп."));
    }

    #[test]
    fn words_keep_their_spacing() {
        let mut t = Transcript::default();
        let words = vec![Word { text: "Привет,".into(), start_ms: Some(0), end_ms: Some(400), confidence: Some(0.9) }, Word::plain(" мир. ")];
        t.apply(&Heard { words, ..Heard::default() });
        assert_eq!(t.final_text, "Привет, мир. ");
    }
}
