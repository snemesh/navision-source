// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What of the quick voice's answer is said aloud: its phrase as the model
//! wrote it, only shaped for the voice — its first line, its first sentence
//! (a second one is the answer's), words that wait for more taken off its
//! end and the end marked. Nothing is judged by its sense and no word is put
//! in: what is fit to say is the model's to decide from what it is told
//! (`super::prompt`). Before 14.11 a list of words judged it, and of 55
//! phrases it silenced on 13.11 about 39 were fine, while invented acts
//! slipped through («Хорошо, перезапускаю процесс Помощника»). Silence comes
//! only from the model («\[молчу\]»), or when the answer is no phrase at all:
//! markup, nothing, a runaway, its reasoning in another language.

use super::Event;
use crate::wire::is_silent;

/// Words a phrase cannot end on: they wait for more, and the voice says the
/// phrase as if cut off («Согласна, это баг, сейчас…», live 13.11).
const DANGLING: [&str; 30] = [
    "и", "а", "но", "или", "что", "чтобы", "как", "если", "когда", "потому", "поэтому", "на", "в", "во", "с", "со", "к", "по", "о", "об", "у",
    "за", "из", "от", "до", "для", "про", "при", "сейчас", "это",
];
/// A phrase is at least this many words and at most this many: more is no
/// quick phrase but the model running on (its reasoning, an answer).
const WORDS: std::ops::RangeInclusive<usize> = 2..=16;

/// The phrase to say of `answer` to `event`; `None`: say nothing.
pub fn tidy(answer: &str, event: &Event) -> Option<String> {
    let line = answer.lines().map(str::trim).find(|l| !l.is_empty())?;
    let line = line.trim_matches(|c: char| matches!(c, '"' | '«' | '»' | '\'' | '`' | '*' | ' '));
    // One thought: a second sentence is the answer's («Рада, что выспался! Давай …»); its mark stays.
    let line = match line.find(['.', '!', '?']).filter(|&at| !line[at..].trim_start_matches(['.', '!', '?', '…', ' ']).is_empty()) {
        Some(at) if !line[..at].contains('…') => &line[..at + 1],
        _ => line,
    };
    let whole = whole(line)?;
    let line = whole.as_str();
    // Its silence, or a tool's syntax: no phrase.
    if is_silent(line) || line.contains("[молчу]") || line.contains(['<', '>', '{', '}', '[', ']']) {
        return None;
    }
    if !WORDS.contains(&line.split_whitespace().count()) {
        return None;
    }
    // Its reasoning in another language («Routine plan step, … stays silent», 13.11) is no phrase.
    let told = match event {
        Event::Said(t) | Event::News(t) | Event::Act(t) => t.to_lowercase(),
    };
    let letters = |t: &str| (t.chars().filter(|c| ('а'..='я').contains(c) || *c == 'ё').count(), t.chars().filter(char::is_ascii_alphabetic).count());
    let ((told_ru, told_en), (ru, en)) = (letters(&told), letters(&line.to_lowercase()));
    if told_ru > told_en && en > ru {
        return None;
    }
    Some(whole)
}

/// `line` as a whole phrase for the voice: words that wait for more taken
/// off its end, and its end marked — the model's «.», «!» or «…» kept, a
/// full stop where it has none, so the voice says it finished. `None`: too
/// little is left.
fn whole(line: &str) -> Option<String> {
    let mut text = line.trim().replace("...", "…");
    loop {
        let body = text.trim_end_matches(['.', '!', '?', ',', ';', ':', '—', '-', ' ', '…']);
        let last = body.rsplit(|c: char| c.is_whitespace() || c == ',').find(|w| !w.is_empty()).unwrap_or_default();
        if last.is_empty() || !DANGLING.contains(&last.to_lowercase().as_str()) {
            break;
        }
        text = body[..body.len() - last.len()].trim_end().to_string();
    }
    let body = text.trim_end_matches(['.', '!', '?', ',', ';', ':', '—', '-', ' ', '…']);
    if body.split_whitespace().count() < *WORDS.start() {
        return None;
    }
    let mark = match text[body.len()..].trim() {
        m if m.starts_with('!') => "!",
        m if m.starts_with('?') => "?",
        m if m.starts_with('…') => "…",
        _ => ".",
    };
    Some(format!("{body}{mark}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(t: &str) -> Event {
        Event::Said(t.into())
    }

    #[test]
    fn a_live_phrase_is_said_as_written() {
        let news = Event::News("Задача 312 ждёт ответа: какую сборку брать?".into());
        assert_eq!(tidy("Ага, она спрашивает про сборку, секунду.", &news).as_deref(), Some("Ага, она спрашивает про сборку, секунду."));
        assert_eq!(tidy("«Так, что-то пришло, сейчас гляну…»\n", &news).as_deref(), Some("Так, что-то пришло, сейчас гляну…"), "its own «…» kept");
        assert_eq!(tidy("Хм, обновлять сегодня, смотрите,", &said("обновлять сегодня?")).as_deref(), Some("Хм, обновлять сегодня, смотрите."));
    }

    #[test]
    fn a_phrase_cut_off_on_a_word_that_waits_for_more_is_said_whole_and_marked() {
        // The model's own answers, live 13.11: the voice said them as if cut off.
        let e = said("а что с задачами?");
        let cases = [
            ("Согласна, это баг, сейчас", Some("Согласна, это баг.")),
            ("Текст вопроса у меня обрезается, поэтому", Some("Текст вопроса у меня обрезается.")),
            ("Да, логично, пауза лишняя, если ответа ещё нет", Some("Да, логично, пауза лишняя, если ответа ещё нет.")),
            ("Рада, что выспался! Давай сейчас посмотрю, как", Some("Рада, что выспался!")),
            ("Посмотрим, что там пришло...", Some("Посмотрим, что там пришло…")),
            ("Ну и", None),
        ];
        for (answer, want) in cases {
            assert_eq!(tidy(answer, &e).as_deref(), want, "{answer}");
        }
    }

    /// 14.11: no list of words judges the phrase. What the filter silenced on
    /// 13.11 though the phrase was fine is said; whether it fits is the
    /// model's call from its instructions and context.
    #[test]
    fn nothing_is_silenced_for_its_words() {
        let e = said("Расскажи, как у нас дела");
        for answer in [
            "Собираю последние новости по задачам и исправлениям.",
            "Задача 312 снова спрашивает про сборку.",
            "Поняла, посмотрю именно эту реплику.",
            "Тут вопрос про Telegram: подключать сейчас или позже.",
        ] {
            assert_eq!(tidy(answer, &e).as_deref(), Some(answer), "{answer}");
        }
    }

    #[test]
    fn silence_markup_a_runaway_and_reasoning_in_english_are_no_phrase() {
        let e = said("ага");
        for answer in ["[молчу]", "  [молчу]  ", "", "<invoke>", "Получила", &"слово ".repeat(20)] {
            assert_eq!(tidy(answer, &e), None, "{answer:?}");
        }
        let news = Event::News("[обновления задач]\nЗадача 328 ждёт ответа человека".into());
        assert_eq!(tidy("Routine plan step, nothing new for the person — stays silent…", &news), None);
        assert!(tidy("Codex ответил, сейчас гляну…", &said("а что с Codex?")).is_some(), "a name in Latin is fine");
    }

    /// The phrase is always the model's own (asked 13.11: no dictionary of
    /// ready phrases): what is said is a start of its answer, or nothing.
    #[test]
    fn what_is_said_is_always_the_models_own_words_or_nothing() {
        let news = Event::News("Задача 344 закончила: ревью нашло ошибки".into());
        for answer in ["Про пограничные случаи сейчас расскажу.", "Ревью закончилось, сейчас расскажу. Там много всего", "Посмотрим, что там пришло...", "[молчу]"] {
            let Some(phrase) = tidy(answer, &news) else { continue };
            let own = answer.replace("...", "…");
            assert!(own.starts_with(phrase.trim_end_matches(['.', '!', '…'])), "«{phrase}» is not the model's own «{answer}»");
        }
    }
}
