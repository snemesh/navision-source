// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How far a speech's text has sounded, by sample, for a client that plays
//! it itself ([`nova_voice::Span`]): with a voice that says where each
//! character sounds ([`super::heard::Mark`]), a span at each word's end as
//! its marks come; and at the end, one for all of the text. Spans only grow,
//! in characters and in samples. Pure: no clock, no I/O.

use super::heard::{placed, Mark};
use nova_voice::{audio::OUT_RATE, Span};

#[derive(Default)]
pub struct Spans {
    marks: Vec<Mark>,
    /// The last span told.
    chars: usize,
    sample: u64,
}

impl Spans {
    /// More marks of the speech, whose text so far is `text` (`closed`: all
    /// of it): the spans of the words that have now sounded to their end.
    pub fn marks(&mut self, text: &str, more: Vec<Mark>, closed: bool) -> Vec<Span> {
        self.marks.extend(more);
        let (placed, exact) = placed(text, &self.marks);
        let chars: Vec<char> = text.chars().collect();
        let mut out = Vec::new();
        for (n, end) in placed {
            // A word ends where a space follows it, or the text does once it is all here.
            let ends_word = chars.get(n).map_or(closed, |c| c.is_whitespace());
            if n > self.chars && ends_word {
                out.extend(self.tell(n, (f64::from(end.max(0.0)) * f64::from(OUT_RATE)).round() as u64, exact));
            }
        }
        out
    }

    /// The speech's sound ended at `sample`: all its `text` has sounded.
    pub fn end(&mut self, text: &str, sample: u64, exact: bool) -> Option<Span> {
        let n = text.chars().count();
        (n > self.chars).then(|| self.tell(n, sample, exact)).flatten()
    }

    fn tell(&mut self, chars: usize, sample: u64, exact: bool) -> Option<Span> {
        let sample = sample.max(self.sample);
        self.chars = chars;
        self.sample = sample;
        Some(Span { chars: u32::try_from(chars).unwrap_or(u32::MAX), sample, exact })
    }

    /// The voice said where its characters sound.
    pub fn marked(&self) -> bool {
        !self.marks.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(text: &str, from: f32) -> Vec<Mark> {
        text.chars().enumerate().map(|(i, ch)| Mark { ch, start: from + i as f32 * 0.1, end: from + (i + 1) as f32 * 0.1 }).collect()
    }

    #[test]
    fn a_span_at_each_word_end_as_the_marks_come() {
        let mut s = Spans::default();
        let spans = s.marks("Да, мир", marks("Да, ", 0.0), false);
        assert_eq!(spans, [Span { chars: 3, sample: 7_200, exact: true }], "«Да,» sounded by 0.3 s");
        assert!(s.marks("Да, мир", marks("ми", 0.4), false).is_empty(), "«мир» has not ended");
        assert!(s.marks("Да, мир", marks("р", 0.6), false).is_empty(), "more text may follow it");
        assert_eq!(s.marks("Да, мир.", marks(".", 0.7), true), [Span { chars: 8, sample: 19_200, exact: true }]);
        assert_eq!(s.end("Да, мир.", 20_000, true), None, "all of it was told");
        assert!(s.marked());
    }

    #[test]
    fn without_marks_one_span_at_the_end() {
        let mut s = Spans::default();
        assert_eq!(s.end("Готово.", 24_000, false), Some(Span { chars: 7, sample: 24_000, exact: false }));
        assert!(!s.marked());
    }

    #[test]
    fn spans_never_go_back() {
        let mut s = Spans::default();
        s.marks("Раз два", marks("Раз ", 1.0), false);
        let end = s.end("Раз два", 100, false).unwrap();
        assert_eq!((end.chars, end.sample), (7, 31_200), "not before «Раз» was told to end");
    }
}
