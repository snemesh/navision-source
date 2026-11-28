// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A typed token read as a word of a language: punctuation around it cut
//! off, the letters inside checked, the case pattern noted.

use crate::Language;

/// Punctuation a word may start or end with («(привет», «hello,»).
const LEAD: &str = "\"'«„“‘([{-";
const TRAIL: &str = ".,!?;:\"'»“”’)]}…-";

/// How the letters of a word are cased.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Lower,
    /// The first letter only: a sentence's start or a name.
    Capital,
    /// Two or more letters, all capitals: an abbreviation or shouting.
    Upper,
    /// Anything else («iPhone», «McDonald»): typed so on purpose.
    Mixed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spelling {
    /// The word in lower case, without the punctuation around it.
    pub core: String,
    pub shape: Shape,
    /// Its letters (hyphens not counted).
    pub letters: usize,
}

/// `text` as a word of `lang`: letters, maybe joined by hyphens, between
/// optional punctuation. `None` when anything else is inside, or there is
/// no letter at all.
pub fn spell(text: &str, lang: &dyn Language) -> Option<Spelling> {
    let letter = |c: char| c.to_lowercase().all(|l| lang.is_letter(l)) && c != '\'';
    let core = text.trim_start_matches(|c: char| LEAD.contains(c) && !letter(c));
    let core = core.trim_end_matches(|c: char| TRAIL.contains(c) && !letter(c));
    if !core.starts_with(letter) || !core.ends_with(letter) {
        return None;
    }
    let mut letters = 0;
    for c in core.chars() {
        if c.is_alphabetic() || c == '\'' {
            if !c.to_lowercase().all(|l| lang.is_letter(l)) {
                return None;
            }
            letters += usize::from(c != '\'');
        } else if c != '-' {
            return None;
        }
    }
    if core.contains("--") {
        return None;
    }
    let cased: Vec<char> = core.chars().filter(|c| c.is_alphabetic()).collect();
    let upper = |c: &char| c.is_uppercase();
    let shape = if !cased.iter().any(upper) {
        Shape::Lower
    } else if upper(&cased[0]) && !cased[1..].iter().any(upper) {
        Shape::Capital
    } else if cased.len() > 1 && cased.iter().all(upper) {
        Shape::Upper
    } else {
        Shape::Mixed
    };
    Some(Spelling { core: core.to_lowercase(), shape, letters })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ENGLISH, RUSSIAN};

    fn sp(text: &str, lang: &dyn Language) -> Option<(String, Shape, usize)> {
        spell(text, lang).map(|s| (s.core, s.shape, s.letters))
    }

    #[test]
    fn punctuation_around_is_cut_inside_is_not() {
        assert_eq!(sp("hello,", &ENGLISH), Some(("hello".into(), Shape::Lower, 5)));
        assert_eq!(sp("«Привет!»", &RUSSIAN), Some(("привет".into(), Shape::Capital, 6)));
        assert_eq!(sp("кто-то", &RUSSIAN), Some(("кто-то".into(), Shape::Lower, 5)));
        assert_eq!(sp("don't", &ENGLISH), Some(("don't".into(), Shape::Lower, 4)));
        assert_eq!(sp("hel;lo", &ENGLISH), None);
        assert_eq!(sp("a.b", &ENGLISH), None);
        assert_eq!(sp("pass1word", &ENGLISH), None);
        assert_eq!(sp("snake_case", &ENGLISH), None);
        assert_eq!(sp("...", &ENGLISH), None);
        assert_eq!(sp("привет", &ENGLISH), None);
        assert_eq!(sp("a--b", &ENGLISH), None);
    }

    #[test]
    fn letters_of_one_layout_are_punctuation_of_another() {
        // «ж» is «;» on a US board: in Russian it is a letter, not a trail.
        assert_eq!(sp("уж", &RUSSIAN), Some(("уж".into(), Shape::Lower, 2)));
        assert_eq!(sp("vj;tn", &ENGLISH), None);
    }

    #[test]
    fn shapes() {
        assert_eq!(sp("NASA", &ENGLISH).unwrap().1, Shape::Upper);
        assert_eq!(sp("iPhone", &ENGLISH).unwrap().1, Shape::Mixed);
        assert_eq!(sp("Москва", &RUSSIAN).unwrap().1, Shape::Capital);
        assert_eq!(sp("I", &ENGLISH).unwrap().1, Shape::Capital);
    }
}
