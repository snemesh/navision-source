// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the microphone heard, judged: the assistant's own voice coming back
//! from the speakers (an echo, not the user), «стоп», a «угу» that only
//! listens. Pausing the microphone and bringing it back is [`super::mic`]'s.
//!
//! This is the second line behind the echo canceller of `nova-voxd`, and the
//! only one where there is none. The rules are what held up in practice:
//! only an interim of at least [`BARGE_IN_CHARS`] characters
//! ([`BARGE_IN_CHARS_CANCELLED`] with the canceller on) that is at most
//! half like what was just said (and not a «угу» alone) interrupts the
//! speech, and a finished phrase is checked for echo again however it
//! began. Likeness counts only the words that tell ([`key_words`]): each
//! once, none shorter than three letters.

use std::collections::HashSet;

// Heard in every language Помощник speaks: the user may say a word of another.

/// Words that stop the speech, said on their own (and the agent's turn when
/// nothing is spoken). Every form a person says: «Остановить.» to a long
/// answer went to the dispatcher as a request (2026-11-04).
const STOP: &[&str] = &[
    "стоп", "хватит", "замолчи", "замолчите", "помолчи", "остановись", "остановитесь", "остановить", "останови", "прекрати", "перестань",
    "тихо", "тише", "стой", "отмена", // ru
    "stop", "enough", "cancel", "quiet", // en
    "досить", "зупинись", "зупини", "замовкни", "припини", "стій", "скасуй", // uk
    "stoj", "dosť", "stačí", "prestaň", "zastav", "ticho", "zruš", // sk
];
/// Words that only say «I am listening» over the speech: a phrase of
/// nothing else did not mean to stop it ([`super::resume`]).
const BACKCHANNEL: &[&str] = &[
    "угу", "ага", "да", "ну", "мм", "ммм", "хм", "ок", "окей", "ясно", "понятно", "так", // ru
    "uh", "huh", "mhm", "mm", "yeah", "yes", "ok", "okay", "right", "sure", // en
    "еге", "так", "зрозуміло", "ясно", // uk
    "áno", "hm", "jasné", "aha", "dobre", // sk
];
/// Share of heard words found in what was just said for it to count as
/// echo: more than half. Half is the user's: a question about the answer
/// has its words, and a phrase dropped as echo is lost without a trace,
/// where echo sent is only a request the agent keeps silent to.
const ECHO_SHARE: f32 = 0.5;
/// Words shorter than this («а», «я», «не», «и») are in every phrase and
/// every speech: they tell nothing of where a phrase came from. Repeats
/// tell nothing either: «что… что… что» in a question is one word (#1108).
const KEY_LETTERS: usize = 3;
/// The shortest interim (letters, digits and the spaces between) that may
/// interrupt the speech: shorter ones are too often a word misheard from
/// the speakers.
pub const BARGE_IN_CHARS: usize = 12;
/// The same with the speakers taken out of the microphone: what is heard
/// is the user, and a word is enough (about half a second of speech, where
/// twelve characters took two seconds of talking over the answer).
pub const BARGE_IN_CHARS_CANCELLED: usize = 6;
/// The shortest end of a phrase, cut off mid-word («Подожди. Оста…»), that
/// counts as the stop word it begins.
const CUT_STOP: usize = 4;

/// The words of `text`: lower case, letters and digits only.
pub fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase().replace('ё', "е"))
        .collect()
}

/// «Стоп» (or «хватит», «stop»…), maybe with a word around it: a short
/// phrase that is a stop word above all.
pub fn is_stop(text: &str) -> bool {
    !stop_words(text).is_empty()
}

/// The stop words of a short phrase (none in a longer one): whole, or its
/// last word cut off mid-word, at least [`CUT_STOP`] letters of one.
fn stop_words(text: &str) -> Vec<String> {
    let w = words(text);
    if w.len() > 3 {
        return Vec::new();
    }
    let last = w.len().saturating_sub(1);
    let cut = |w: &str| w.chars().count() >= CUT_STOP && STOP.iter().any(|s| s.starts_with(w));
    w.iter().enumerate().filter(|(i, w)| STOP.contains(&w.as_str()) || (*i == last && cut(w))).map(|(_, w)| w.clone()).collect()
}

/// «Угу», «да-да», «понятно»: a short phrase of nothing but [`BACKCHANNEL`].
pub fn is_backchannel(text: &str) -> bool {
    let w = words(text);
    !w.is_empty() && w.len() <= 3 && w.iter().all(|w| BACKCHANNEL.contains(&w.as_str()))
}

/// «Стоп» from the user, not the assistant reading a stop word aloud: a stop
/// phrase with a stop word that no word of `said` begins with.
pub fn is_users_stop(text: &str, said: &[String]) -> bool {
    let said: HashSet<String> = said.iter().flat_map(|s| words(s)).collect();
    stop_words(text).iter().any(|w| !said.iter().any(|s| s.starts_with(w.as_str())))
}

/// The words of `text` that tell where it came from: each once, and none
/// shorter than [`KEY_LETTERS`] — all of them, each once, when it has no
/// longer one.
pub fn key_words(text: &str) -> Vec<String> {
    let mut all = words(text);
    let mut seen = HashSet::new();
    all.retain(|w| seen.insert(w.clone()));
    let long: Vec<String> = all.iter().filter(|w| w.chars().count() >= KEY_LETTERS).cloned().collect();
    if long.is_empty() {
        all
    } else {
        long
    }
}

/// How much of `heard` is the words of `said`: the share of its
/// [`key_words`] found there, 1 for nothing heard.
pub fn likeness(heard: &str, said: &[String]) -> f32 {
    let heard = key_words(heard);
    if heard.is_empty() {
        return 1.0;
    }
    let said: HashSet<String> = said.iter().flat_map(|s| words(s)).collect();
    let found = heard.iter().filter(|w| said.contains(*w)).count();
    found as f32 / heard.len() as f32
}

/// Whether `heard` is mostly the words of `said` (the assistant hearing
/// itself through the speakers). Nothing heard counts as echo too.
pub fn is_echo(heard: &str, said: &[String]) -> bool {
    likeness(heard, said) > ECHO_SHARE
}

/// Whether an interim heard over the speech is the user talking: at least
/// [`BARGE_IN_CHARS`] long ([`BARGE_IN_CHARS_CANCELLED`] when `cancelled`:
/// the speakers are taken out of the microphone), at most half like
/// what was said, and more than a «угу, ну да» that only listens.
pub fn is_barge_in(interim: &str, said: &[String], cancelled: bool) -> bool {
    let length = words(interim).join(" ").chars().count();
    let least = if cancelled { BARGE_IN_CHARS_CANCELLED } else { BARGE_IN_CHARS };
    length >= least && !is_echo(interim, said) && !is_backchannel(interim)
}

/// [`key_words`] of `heard` that are not in `said`: what the user said of
/// their own.
pub fn own_words(heard: &str, said: &[String]) -> usize {
    let said: HashSet<String> = said.iter().flat_map(|s| words(s)).collect();
    key_words(heard).iter().filter(|w| !said.contains(*w)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_words_on_their_own() {
        for stop in ["Стоп", "стоп!", "Хватит.", "stop", "Стоп, стоп", "ну хватит уже", "Остановить.", "Замолчи", "помолчи, пожалуйста", "Подожди. Оста"] {
            assert!(is_stop(stop), "{stop}");
        }
        let not = ["", "Остановка автобуса где-то здесь", "стоп-кран в поезде работает?", "дальше", "где остановка", "сто", "Оста и ещё"];
        for not in not {
            assert!(!is_stop(not), "{not}");
        }
    }

    #[test]
    fn the_assistants_own_voice_is_echo() {
        let said = vec!["Готово, я установил Docker и проверил, что он работает.".to_string()];
        assert!(is_echo("установил docker и проверил", &said));
        assert!(is_echo("Готово я установил", &said));
        assert!(!is_echo("а теперь удали его", &said));
        assert!(!is_echo("Docker удали пожалуйста", &said), "one shared word is not echo");
        assert!(is_echo("", &said));
        assert_eq!(own_words("проверил а теперь удали", &said), 2, "«а» is too short to tell");
        assert_eq!(words("Ёлка, ЁЖ и 3D-печать"), ["елка", "еж", "и", "3d", "печать"]);
    }

    #[test]
    fn more_than_half_like_the_speech_is_echo() {
        let said = vec!["Сейчас проверю свободное место на диске.".to_string()];
        assert!(is_echo("проверю место где-то", &said), "2 of 3 words that tell");
        assert!(!is_echo("место на диске занято чем", &said), "half is the user's: 2 of 4 words");
        assert!(!is_echo("проверю что там с памятью", &said), "1 of 5 words");
        assert_eq!(likeness("", &said), 1.0);
        assert!((likeness("диске и памяти", &said) - 0.5).abs() < 1e-6, "«и» tells nothing");
        assert!((likeness("на диске диске диске и памяти", &said) - 0.5).abs() < 1e-6, "a word said again is one");
        assert_eq!(likeness("на", &said), 1.0, "short words only: they are all there is");
        assert_eq!(key_words("А что, что такое флак? Флаки — это что"), ["что", "такое", "флак", "флаки", "это"]);
    }

    #[test]
    fn only_a_long_interim_unlike_the_speech_interrupts_it() {
        let said = vec!["Готово, я установил Docker и проверил, что он работает.".to_string()];
        // Short: a word or two misheard from the speakers, or a «да».
        assert!(!is_barge_in("да нет", &said, false));
        assert!(!is_barge_in("подожди", &said, false), "7 characters");
        // Long and the user's own.
        assert!(is_barge_in("подожди минутку", &said, false));
        assert!(is_barge_in("проверил а теперь удали", &said, false), "1 of 4 words is the speech's");
        // Long but the speech coming back.
        assert!(!is_barge_in("установил docker и проверил", &said, false));
        assert!(!is_barge_in("docker удали проверил", &said, false), "2 of 3 words are the speech's");
        // Punctuation and spaces do not make it longer.
        assert!(!is_barge_in("  да,   да,   да!  ", &said, false));
    }

    #[test]
    fn with_the_echo_cancelled_a_word_interrupts() {
        let said = vec!["Готово, я установил Docker и проверил, что он работает.".to_string()];
        assert!(is_barge_in("подожди", &said, true));
        assert!(is_barge_in("остано", &said, true), "a word on its way");
        assert!(!is_barge_in("да да", &said, true), "a «да» over the answer is no interruption");
        assert!(!is_barge_in("угу ну да", &said, true), "nor a longer «угу» (#1107)");
        assert!(is_barge_in("угу а что за база", &said, true), "a question after it is");
        assert!(!is_barge_in("установил", &said, true), "the speech's own word still is not the user");
    }

    #[test]
    fn a_backchannel_is_a_short_phrase_of_listening_words_alone() {
        for yes in ["Угу.", "да-да", "ага, понятно", "Ok", "мм"] {
            assert!(is_backchannel(yes), "{yes}");
        }
        for not in ["", "да, удали его", "стоп", "угу угу угу угу", "нет"] {
            assert!(!is_backchannel(not), "{not}");
        }
    }

    #[test]
    fn a_stop_word_the_assistant_reads_is_not_the_users() {
        let said = vec!["Отмена. Тихо закрываю окно.".to_string()];
        assert!(!is_users_stop("Отмена.", &said));
        assert!(!is_users_stop("тихо", &said));
        assert!(is_users_stop("стоп", &said));
        assert!(is_users_stop("Стоп!", &[]));
        assert!(!is_users_stop("закрываю окно", &[]), "no stop word at all");
        // A word cut off: the user's unless the speech has a word it begins.
        assert!(is_users_stop("оста", &said));
        assert!(!is_users_stop("оста", &["Остановлю задачу.".to_string()]));
    }
}
