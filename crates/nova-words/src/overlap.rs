// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where speech that was cut off goes on from: a little before the place it
//! was cut, so the sense is not lost, and never the sentence again (#1329).
//! Back to the nearest punctuation mark — a comma, a full stop, a dash or a
//! hyphen between words, a colon, a semicolon, a question or exclamation
//! mark, an ellipsis, a closing bracket or quote — if one is within
//! [`NEAR`] words; with none that near, [`BACK`] words back. The word the
//! cut fell in is always said whole; a cut between two words, or at the
//! first letter of the next, is in the word before it — the last one heard
//! is always said again, speech never goes on with nothing repeated. Russian and English alike: a dash
//! counts only between words («слово — слово», «a - b»), never inside one
//! («кто-то», «e-mail»), a full stop only before a space («2.5» is a number).

/// How many words before the cut word a mark is looked for.
pub const NEAR: usize = 4;
/// How many words before the cut word speech goes on from when no mark is near.
pub const BACK: usize = 2;

/// Marks that end a clause when a word ends with them.
const ENDS: &[char] = &[',', '.', ':', ';', '?', '!', '…', ')', ']', '»', '"', '”', '\'', '’', '—', '–'];
/// Dashes that stand between words.
const DASHES: &[&str] = &["—", "–", "-", "--", "−"];

/// The byte offset in `text` speech goes on from when it was cut after its
/// first `cut` characters (as heard); `text.len()` when all of it was heard.
pub fn from(text: &str, cut: usize) -> usize {
    let Some((at, next)) = text.char_indices().nth(cut) else { return text.len() };
    // The last word any of which was heard is said whole again: the one the
    // cut fell in — or the one before it, when the cut fell between two
    // words or at the first letter of the next (none of that one was heard:
    // going on from it would say nothing again, and a clock a little fast
    // would lose its first sound).
    let between = next.is_whitespace() || at == word_start(text, at);
    let word = if between { word_start(text, text[..at].trim_end().len()) } else { word_start(text, at) };
    let mut p = word;
    let mut back = None;
    for k in 0..=NEAR {
        let before = text[..p].trim_end();
        if before.is_empty() || ends_clause(before) {
            return p;
        }
        if k == BACK {
            back = Some(p);
        }
        if k == NEAR {
            break;
        }
        p = word_start(text, before.len());
    }
    back.unwrap_or(p)
}

/// The byte offset in `text` of the first word not heard whole when its
/// first `cut` characters were heard; `text.len()` when all of it was. A
/// word is heard once its letters and digits are: cut at the space after
/// it, or at the marks that end it («зелёные|,»), the next word is the
/// first unheard: what the listener is told they missed. Where speech goes
/// on ([`from`]) is before it — the last word heard, or a clause, again.
pub fn unheard(text: &str, cut: usize) -> usize {
    let Some((at, _)) = text.char_indices().nth(cut) else { return text.len() };
    let rest = &text[at..];
    let word_ends = rest.find(char::is_whitespace).unwrap_or(rest.len());
    if rest[..word_ends].chars().any(char::is_alphanumeric) {
        // Letters of it are still to sound: the word the cut fell in.
        return word_start(text, at);
    }
    let after = &rest[word_ends..];
    text.len() - after.trim_start().len()
}

/// Where the word around byte `at` of `text` begins.
fn word_start(text: &str, at: usize) -> usize {
    text[..at].rfind(char::is_whitespace).map_or(0, |space| space + text[space..].chars().next().map_or(1, char::len_utf8))
}

/// `before` (no trailing space) ends a clause: its last word ends with a
/// mark, or is a dash standing alone.
fn ends_clause(before: &str) -> bool {
    let last = &before[word_start(before, before.len())..];
    DASHES.contains(&last) || before.ends_with(ENDS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_word_not_heard_whole() {
        let text = "Тесты зелёные, а установка начнётся.";
        let at = |word: &str| text.find(word).unwrap();
        let chars = |word: &str| text[..at(word)].chars().count();
        assert_eq!(unheard(text, 0), 0);
        assert_eq!(unheard(text, chars("зелёные") + 3), at("зелёные"), "inside it");
        // Its letters heard, the comma not yet; at the space after it; at the next word's first letter.
        assert_eq!(unheard(text, chars("зелёные") + 7), at("а установка"), "only its mark was left");
        assert_eq!(unheard(text, chars("зелёные") + 8), at("а установка"), "at the space");
        assert_eq!(unheard(text, chars("а установка")), at("а установка"));
        assert_eq!(unheard(text, text.chars().count() - 1), text.len(), "only the full stop was left: all heard");
        assert_eq!(unheard(text, 999), text.len());
        // Where it goes on is never the first unheard word with nothing before it: cut at the comma, at the
        // space after it or at the first letter of «а», «зелёные,» was the last word heard, and is said again.
        for cut in [3, 7, 8, 9] {
            assert_eq!(&text[from(text, chars("зелёные") + cut)..], text, "cut {cut} characters into «зелёные, а»");
        }
        // «а» heard: the comma before it is the mark near, and it goes on from «а».
        assert_eq!(&text[from(text, chars("а установка") + 1)..], "а установка начнётся.");
        assert_eq!(&text[from(text, chars("установка") + 2)..], "а установка начнётся.");
    }

    /// What is said again when `text` is cut inside its first `word`.
    fn rest<'a>(text: &'a str, word: &str) -> &'a str {
        let cut = text[..text.find(word).expect("the word")].chars().count() + word.chars().count() / 2;
        &text[from(text, cut)..]
    }

    #[test]
    fn a_comma_near_is_where_it_goes_on() {
        let text = "Задача проверит журналы, соберёт отчёт о сбоях в одном файле.";
        assert_eq!(rest(text, "отчёт"), "соберёт отчёт о сбоях в одном файле.");
        assert_eq!(rest(text, "соберёт"), "соберёт отчёт о сбоях в одном файле.", "cut right after it: only the word cut");
    }

    #[test]
    fn with_no_mark_near_it_goes_two_words_back() {
        let text = "Задача проверит журналы всех служб этой машины за последние сутки и соберёт отчёт.";
        assert_eq!(rest(text, "сутки"), "за последние сутки и соберёт отчёт.");
        // A mark five words back is too far.
        let text = "Готово, теперь задача проверит журналы всех служб машины.";
        assert_eq!(rest(text, "служб"), "журналы всех служб машины.");
    }

    #[test]
    fn cut_at_a_sentence_s_start_it_goes_on_from_that_sentence() {
        let text = "Файл пришёл не из репозитория. Скачанный установщик создаёт другой файл.";
        assert_eq!(rest(text, "Скачанный"), "Скачанный установщик создаёт другой файл.");
        assert_eq!(rest(text, "установщик"), "Скачанный установщик создаёт другой файл.");
        assert_eq!(rest("Файл пришёл вчера.", "Файл"), "Файл пришёл вчера.", "the first word: from the start");
    }

    #[test]
    fn dashes_semicolons_and_ellipses_are_marks_too() {
        let text = "Версия вышла вчера — в ней много нового.";
        assert_eq!(rest(text, "много"), "в ней много нового.");
        assert_eq!(rest("Версия вышла вчера – в ней много нового.", "много"), "в ней много нового.", "en dash");
        assert_eq!(rest("Версия вышла вчера - в ней много нового.", "много"), "в ней много нового.", "hyphen between words");
        assert_eq!(rest("Сборка прошла; тесты зелёные везде.", "зелёные"), "тесты зелёные везде.");
        assert_eq!(rest("Я подумала… может быть, лучше завтра.", "может"), "может быть, лучше завтра.");
        assert_eq!(rest("Я подумала... может быть лучше завтра.", "лучше"), "может быть лучше завтра.");
        assert_eq!(rest("Он сказал «готово» и ушёл домой.", "домой"), "и ушёл домой.", "a closing quote");
        assert_eq!(rest("Задача (про ветки) теперь идёт дальше.", "идёт"), "теперь идёт дальше.", "a closing bracket");
        assert_eq!(rest("Что дальше? Пишу отчёт сейчас.", "отчёт"), "Пишу отчёт сейчас.");
    }

    #[test]
    fn a_dash_or_dot_inside_a_word_is_no_mark() {
        let text = "Кто-то запустил сборку версии 2.5 на сервере ночью.";
        assert_eq!(rest(text, "ночью"), "на сервере ночью.");
        assert_eq!(rest("Пришло письмо на e-mail вашего второго аккаунта сегодня.", "сегодня"), "второго аккаунта сегодня.");
    }

    #[test]
    fn english_too() {
        assert_eq!(rest("The build passed; the tests are green now.", "green"), "the tests are green now.");
        assert_eq!(rest("Done - the release is on the server now.", "server"), "on the server now.");
        assert_eq!(rest("It is installed and the window is open again.", "again"), "is open again.");
    }

    #[test]
    fn heard_to_its_end_nothing_is_left() {
        assert_eq!(from("Готово.", 7), "Готово.".len());
        assert_eq!(from("Готово.", 100), "Готово.".len());
        assert_eq!(from("Готово.", 0), 0);
    }
}
