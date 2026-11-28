// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a word typed in one layout is meant in another: the dictionary
//! first, the trigram model when no dictionary knows the word. The
//! thresholds were set on 90 000 words of the lists the lexicons come
//! from (`data/build.py`): ~99 % of common and ~70 % of rare words typed
//! in the wrong layout are caught, and English words, technical words and
//! random letters typed right stay as they are.

use crate::{spell, Language, Shape};

/// Zipf ×10 a two-letter word needs to replace what was typed: short
/// words of the other layout are everywhere, only the common ones count.
const SHORT_ZIPF: u8 = 40;
/// A known word replaces a known word only if it is this much (×10 in
/// Zipf) more common: «lf» (a subtitle typo) gives way to «да».
const ZIPF_LEAD: u8 = 20;
/// A typed string that reads like its own language (mean trigram cost,
/// bits) is kept unless the other word is common.
const PLAUSIBLE: f32 = 3.0;
const COMMON_ZIPF: u8 = 30;
/// With no dictionary on either side: the other reading must be at most
/// `GOOD` bits a letter, the typed one at least `BAD` and `MARGIN` worse.
const GOOD: f32 = 3.6;
const BAD: f32 = 4.0;
const MARGIN: f32 = 1.0;
const MIN_LETTERS_UNKNOWN: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    Keep,
    /// Switch to the other layout; the larger, the surer.
    Switch(f32),
}

/// `typed` as the active layout's language `src` gave it, against the
/// same keys in a layout of `dst`. `after_src_word`: the word before it
/// in the same run was a word of `src`, so a short word here is one too
/// («Apple vs Google»).
pub fn judge(typed: &str, src: &dyn Language, other: &str, dst: &dyn Language, after_src_word: bool) -> Verdict {
    if src.script() == dst.script() || typed.chars().any(|c| c.is_ascii_digit()) {
        return Verdict::Keep;
    }
    let Some(t) = spell(other, dst) else { return Verdict::Keep };
    if t.letters < 2 || t.shape == Shape::Mixed || (t.letters <= 3 && after_src_word) {
        return Verdict::Keep;
    }
    let s = spell(typed, src);
    let zs = s.as_ref().and_then(|s| src.zipf(&s.core));
    let zt = dst.zipf(&t.core);
    let cs = s.as_ref().and_then(|s| src.cost(&s.core));
    match (zt, zs) {
        (Some(zt), None) => {
            if (t.letters == 2 && zt < SHORT_ZIPF) || (t.shape == Shape::Upper && t.letters < 3) {
                return Verdict::Keep;
            }
            if cs.is_some_and(|c| c < PLAUSIBLE) && zt < COMMON_ZIPF {
                return Verdict::Keep;
            }
            Verdict::Switch(1.0 + zt as f32 / 10.0)
        }
        (Some(zt), Some(zs)) if zt >= zs + ZIPF_LEAD && t.shape != Shape::Upper => Verdict::Switch((zt - zs) as f32 / 10.0),
        (None, None) if t.shape == Shape::Lower && t.letters >= MIN_LETTERS_UNKNOWN => {
            let Some(ct) = dst.cost(&t.core) else { return Verdict::Keep };
            // A typed string with symbols inside reads as nothing at all.
            let cs = cs.unwrap_or(f32::INFINITY);
            if ct <= GOOD && cs >= BAD && cs - ct >= MARGIN {
                Verdict::Switch((cs - ct).min(4.0) / 4.0)
            } else {
                Verdict::Keep
            }
        }
        _ => Verdict::Keep,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ENGLISH as EN, RUSSIAN as RU};

    fn switch(typed: &str, src: &dyn Language, other: &str, dst: &dyn Language) -> bool {
        matches!(judge(typed, src, other, dst, false), Verdict::Switch(_))
    }

    #[test]
    fn russian_typed_on_the_us_layout() {
        for (typed, meant) in [("ghbdtn", "привет"), ("Ghbdtn,", "Привет,"), ("vj;tn", "может"), ("lf", "да"), ("rfr", "как"), ("gthtghjuhfvvbhjdfnm", "перепрограммировать"), ("Cthutq", "владелец")] {
            assert!(switch(typed, &EN, meant, &RU), "{typed} → {meant}");
        }
    }

    #[test]
    fn english_typed_on_the_ru_layout() {
        for (typed, meant) in [("руддщ", "hello"), ("цщкдвб", "world,"), ("вщтэе", "don't"), ("шы", "is")] {
            assert!(switch(typed, &RU, meant, &EN), "{typed} → {meant}");
        }
    }

    #[test]
    fn words_typed_right_stay() {
        for (typed, other) in [("hello", "руддщ"), ("the", "еру"), ("ls", "ды"), ("cd", "св"), ("git", "пше"), ("kubectl", "лгиусед"), ("developer", "Туьуыр"), ("iPhone", "шЗрщту"), ("NASA", "ТФЫФ"), ("API", "ФЗШ")] {
            assert!(!switch(typed, &EN, other, &RU), "{typed}");
        }
        for (typed, other) in [("привет", "ghbdtn"), ("ищи", "bob"), ("кто-то", "rnj-nj")] {
            assert!(!switch(typed, &RU, other, &EN), "{typed}");
        }
    }

    #[test]
    fn secrets_and_code_stay() {
        for (typed, other) in [("ghbdtn123", "привет123"), ("user@mail", "гыук\"ьфшд"), ("foo_bar", "ащщ_ифк"), ("/usr/bin", ".гык.иш"), ("x=1", "ч=1")] {
            assert!(!switch(typed, &EN, other, &RU), "{typed}");
        }
    }

    #[test]
    fn short_words_follow_the_sentence() {
        assert!(matches!(judge("vs", &EN, "мы", &RU, false), Verdict::Switch(_)));
        assert_eq!(judge("vs", &EN, "мы", &RU, true), Verdict::Keep);
        assert_eq!(judge("z", &EN, "я", &RU, false), Verdict::Keep, "one letter waits for the next word");
    }

    #[test]
    fn layouts_of_one_script_never_switch() {
        assert_eq!(judge("ghbdtn", &EN, "ghbdtn", &EN, false), Verdict::Keep);
        assert_eq!(judge("привет", &RU, "привет", &crate::UKRAINIAN, false), Verdict::Keep);
    }
}
