// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where speech cut off goes on from when the desktop could not pause it
//! (an older build, [`super::hold`]): the voice says when a speech began
//! but not how far it got, so the place is reckoned from the time it
//! played at the voice's pace, and the speech goes on a little before it —
//! back to a punctuation mark near, else two words (`nova_words::overlap`,
//! the rule the voice service follows with the place it knows).

use std::time::Duration;

/// Characters a second the voice is taken to say: what the voices of
/// NovaOS said in the talks of 2026-11-12 (59 speeches: 11.7–16.6, half of
/// them under 14.7). 12, a fifth too slow, put the place seconds early on a
/// long answer, and its last sentence was heard twice (#1329); the overlap
/// covers a place reckoned a little late.
pub const PACE: f32 = 14.0;

/// What is left of `text` after it played for `played` (`None`: it never
/// began), with the overlap. Empty when it all played.
pub fn rest(text: &str, played: Option<Duration>) -> &str {
    let Some(played) = played else { return text };
    let heard = (played.as_secs_f32() * PACE) as usize;
    text[nova_words::overlap::from(text, heard)..].trim_start()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "Файл пришёл не из репозитория. Скачанный установщик создаёт другой файл! А у нас лежит другой.";

    /// The time `text` takes to the middle of its first `word`.
    fn to(text: &str, word: &str) -> Option<Duration> {
        let chars = text[..text.find(word).unwrap()].chars().count() + word.chars().count() / 2;
        Some(Duration::from_secs_f32((chars as f32 + 0.5) / PACE))
    }

    #[test]
    fn a_speech_goes_on_a_little_before_where_it_was_cut() {
        assert_eq!(rest(TEXT, None), TEXT, "never began: all of it");
        assert_eq!(rest(TEXT, to(TEXT, "пришёл")), TEXT, "in the first words");
        assert_eq!(rest(TEXT, to(TEXT, "установщик")), "Скачанный установщик создаёт другой файл! А у нас лежит другой.", "back to the sentence's start");
        assert_eq!(rest(TEXT, to(TEXT, "лежит")), "А у нас лежит другой.");
        assert_eq!(rest(TEXT, Some(Duration::from_secs(60))), "", "all of it played");
    }

    #[test]
    fn a_long_clause_goes_on_only_two_words_back() {
        let text = "Задача проверит журналы всех служб этой машины за последние сутки и соберёт отчёт о сбоях.";
        assert_eq!(rest(text, to(text, "сутки")), "за последние сутки и соберёт отчёт о сбоях.");
        let text = "Запустил задачу 135: она поищет по сессиям, веткам и пул-реквестам работу про картинки.";
        assert_eq!(rest(text, to(text, "работу")), "веткам и пул-реквестам работу про картинки.", "back to the comma");
    }
}
