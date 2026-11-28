// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The built-in languages: a frequency dictionary and a letter trigram
//! model per language, made by `data/build.py` and embedded as they are.

use crate::Language;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Script {
    Latin,
    Cyrillic,
}

/// A language from its embedded data: `words` is «word\<TAB>zipf×10» per
/// line sorted by bytes, `tri` the trigram costs in eighths of a bit,
/// indexed by letter positions in `alphabet` plus one (0: the word edge).
pub struct Lexicon {
    name: &'static str,
    script: Script,
    alphabet: &'static str,
    words: &'static str,
    tri: &'static [u8],
}

pub static ENGLISH: Lexicon = Lexicon {
    name: "en",
    script: Script::Latin,
    alphabet: "abcdefghijklmnopqrstuvwxyz'",
    words: include_str!("../data/en.words"),
    tri: include_bytes!("../data/en.tri"),
};

pub static RUSSIAN: Lexicon = Lexicon {
    name: "ru",
    script: Script::Cyrillic,
    alphabet: "абвгдеёжзийклмнопрстуфхцчшщъыьэюя",
    words: include_str!("../data/ru.words"),
    tri: include_bytes!("../data/ru.tri"),
};

pub static UKRAINIAN: Lexicon = Lexicon {
    name: "uk",
    script: Script::Cyrillic,
    alphabet: "абвгґдеєжзиіїйклмнопрстуфхцчшщьюя'",
    words: include_str!("../data/uk.words"),
    tri: include_bytes!("../data/uk.tri"),
};

/// The language of an xkb layout code, if there is a lexicon for it.
pub fn language_of_xkb(code: &str) -> Option<&'static dyn Language> {
    match code {
        "us" | "gb" => Some(&ENGLISH),
        "ru" => Some(&RUSSIAN),
        "ua" => Some(&UKRAINIAN),
        _ => None,
    }
}

impl Lexicon {
    /// 1 + the letter's place in the alphabet.
    fn index(&self, c: char) -> Option<usize> {
        self.alphabet.chars().position(|a| a == c).map(|i| i + 1)
    }

    /// The line of `word`, by a binary search over the sorted text: each
    /// probe goes back to the start of the line it lands in.
    fn line(&self, word: &str) -> Option<&'static str> {
        let text = self.words;
        let bytes = text.as_bytes();
        let (mut lo, mut hi) = (0, bytes.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            let start = bytes[lo..mid].iter().rposition(|&b| b == b'\n').map_or(lo, |p| lo + p + 1);
            let end = bytes[start..].iter().position(|&b| b == b'\n').map_or(bytes.len(), |p| start + p);
            let line = &text[start..end];
            let key = line.split_once('\t').map_or(line, |(w, _)| w);
            match key.as_bytes().cmp(word.as_bytes()) {
                std::cmp::Ordering::Equal => return Some(line),
                std::cmp::Ordering::Less => lo = end + 1,
                std::cmp::Ordering::Greater => hi = start,
            }
        }
        None
    }
}

impl Language for Lexicon {
    fn name(&self) -> &'static str {
        self.name
    }

    fn script(&self) -> Script {
        self.script
    }

    fn is_letter(&self, c: char) -> bool {
        self.index(c).is_some()
    }

    fn zipf(&self, word: &str) -> Option<u8> {
        if word.is_empty() {
            return None;
        }
        if let Some(line) = self.line(word) {
            return line.split_once('\t')?.1.parse().ok();
        }
        // The lists split English contractions («don», «'t»): a stem with
        // a usual ending is as common as the stem.
        let (stem, end) = word.split_once('\'')?;
        ["s", "t", "m", "d", "ll", "re", "ve"].contains(&end).then(|| self.zipf(stem)).flatten()
    }

    fn cost(&self, word: &str) -> Option<f32> {
        let n = self.alphabet.chars().count() + 1;
        let mut seq = vec![0, 0];
        for c in word.chars() {
            seq.push(self.index(c)?);
        }
        seq.push(0);
        let costs = seq.windows(3).map(|w| self.tri.get((w[0] * n + w[1]) * n + w[2]).copied().unwrap_or(255) as f32);
        let (sum, count) = costs.fold((0.0, 0), |(s, k), c| (s + c, k + 1));
        Some(sum / count as f32 / 8.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_has_the_shapes_build_py_writes() {
        for lex in [&ENGLISH, &RUSSIAN, &UKRAINIAN] {
            let n = lex.alphabet.chars().count() + 1;
            assert_eq!(lex.tri.len(), n * n * n, "{}", lex.name);
            let mut prev = "";
            for line in lex.words.lines() {
                let (w, z) = line.split_once('\t').expect("word<TAB>zipf");
                assert!(prev.as_bytes() < w.as_bytes(), "{}: sorted, no repeats: {prev} {w}", lex.name);
                assert!(z.parse::<u8>().is_ok());
                assert!(w.chars().all(|c| lex.is_letter(c)), "{}: {w}", lex.name);
                prev = w;
            }
        }
    }

    #[test]
    fn every_word_is_found_and_others_are_not() {
        for lex in [&ENGLISH, &RUSSIAN] {
            for line in lex.words.lines().step_by(97) {
                let (w, z) = line.split_once('\t').unwrap();
                assert_eq!(lex.zipf(w), z.parse().ok(), "{w}");
            }
        }
        assert!(ENGLISH.zipf("the").unwrap() > 70);
        assert!(RUSSIAN.zipf("привет").unwrap() > 40);
        assert_eq!(ENGLISH.zipf("ghbdtn"), None);
        assert_eq!(RUSSIAN.zipf("руддщ"), None);
        assert_eq!(ENGLISH.zipf(""), None);
        assert_eq!(ENGLISH.zipf("don't"), ENGLISH.zipf("don"));
        assert_eq!(ENGLISH.zipf("don'x"), None);
        // Before the first and after the last line.
        assert_eq!(ENGLISH.zipf("\u{1}"), None);
        assert_eq!(RUSSIAN.zipf("яяяяяя"), None);
    }

    #[test]
    fn trigram_costs_tell_words_from_noise() {
        let word = ENGLISH.cost("understanding").unwrap();
        let noise = ENGLISH.cost("ghbdtncndez").unwrap();
        assert!(word < 3.5 && noise > 4.5, "{word} {noise}");
        let word = RUSSIAN.cost("перепрограммировать").unwrap();
        let noise = RUSSIAN.cost("гуддщцщкдв").unwrap();
        assert!(word < 3.5 && noise > 4.5, "{word} {noise}");
        assert_eq!(ENGLISH.cost("héllo"), None);
        assert!(language_of_xkb("ru").is_some_and(|l| l.script() == Script::Cyrillic));
        assert!(language_of_xkb("de").is_none());
    }
}
