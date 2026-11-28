// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the user said aloud to a question read to them — «Отправить в
//! «Семья» от вашего имени? …» of an MCP server ([`crate::elicit`]): a
//! plain yes, a no, or neither.
//!
//! The answer sends a message from the person's account, so only words
//! that are nothing but agreement count as yes: «Да, отправляй», «ок»,
//! «подтверждаю». Anything with a «нет», «не», «стоп», «подожди» in it is
//! a no, whatever else it says («да нет, поменяй начало»): refusing is
//! always safe. Everything else — a yes with a condition («да, только
//! добавь спасибо»), a question, another request — is neither, and the
//! question still waits. The lists are closed on purpose: a model's guess
//! of what was meant must not be what sends.
//!
//! A question with options (a task's card in its dispatcher's chat,
//! #1782) is answered aloud only by an option's label said as it is
//! written — «Вариант Б», «PDF» — at most with a word of agreement
//! around it («давай PDF», «PDF, пожалуйста»): [`option`]. A label that
//! only appears inside a longer request is not chosen.
//!
//! Both sides read the words with this: the window, to know what to ask
//! of the service ([`crate::wire::Request::AnswerSaid`]), and the
//! service, which takes a spoken yes only for words that are one.

/// What the words were to the question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    /// Nothing but agreement.
    Yes,
    /// A refusal; `only`: nothing else was said (else the words are also a
    /// request to pass on: «нет, поменяй начало»).
    No { only: bool },
    Neither,
}

/// Agreement on its own, each a whole word. No infinitives («отправить?»
/// is a question), nothing that is as often a goodbye, a sigh or a filler
/// («давай», «ладно», «хорошо», «ну»).
pub(crate) const YES: &[&str] = &[
    "да", "ага", "ок", "окей", "отправляй", "отправляйте", "отправь", "отправьте", "отправляем", "подтверждаю",
    "разрешаю", "согласен", "согласна", "yes", "yep", "yeah", "ok", "okay", "send", "confirm", "надсилай", "áno", "ano",
];

/// Refusal or «not yet», each a whole word.
pub(crate) const NO: &[&str] = &[
    "нет", "не", "ни", "стоп", "стой", "стойте", "отмена", "отмени", "отмените", "отменить", "отменяй", "отставить",
    "подожди", "подождите", "погоди", "погодите", "постой", "нельзя", "отклонить", "отклоняю", "запрещаю", "рано", "no",
    "nope", "not", "don't", "dont", "cancel", "stop", "wait", "ні", "nie",
];

/// Words that add nothing to a yes: never a yes alone, and none that
/// begins something more («и», «вот», «тогда», «сейчас», «ну»: «Да ну»,
/// «Да, сейчас», «Хорошо, тогда…» are not agreement).
pub(crate) const WITH_YES: &[&str] = &["хорошо", "давай", "давайте", "пожалуйста", "конечно", "можно", "все", "сообщение", "текст", "please", "the", "message"];

/// Words that add nothing to a no: «нет, не надо пока отправлять».
pub(crate) const WITH_NO: &[&str] = &[
    "надо", "нужно", "пока", "отправлять", "отправляй", "отправь", "отправить", "send", "do", "ну", "все", "это", "его", "ее", "сейчас", "пожалуйста",
    "сообщение", "текст", "please", "it", "the", "message",
];

/// The longest agreement taken as one, in words: a longer phrase says
/// more than yes.
const YES_WORDS: usize = 4;

/// The words of `text`, lower case, «ё» as «е».
pub(crate) fn words(text: &str) -> Vec<String> {
    let lower = text.to_lowercase().replace('ё', "е");
    lower.split(|c: char| !(c.is_alphanumeric() || c == '\'')).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// What `text`, a phrase the user said, is to the question read to them.
pub fn said(text: &str) -> Said {
    let words = words(text);
    let is = |list: &[&str], w: &String| list.contains(&w.as_str());
    if words.iter().any(|w| is(NO, w)) {
        let only = words.iter().all(|w| is(NO, w) || is(YES, w) || is(WITH_YES, w) || is(WITH_NO, w));
        return Said::No { only };
    }
    // «Отправить?», «Да?» ask; they do not agree.
    let asks = text.trim_end().ends_with('?');
    let agrees = words.iter().any(|w| is(YES, w)) && words.iter().all(|w| is(YES, w) || is(WITH_YES, w));
    match agrees && !asks && words.len() <= YES_WORDS {
        true => Said::Yes,
        false => Said::Neither,
    }
}

/// Which of `labels` the phrase `text` names, when it is nothing but that
/// label (its words as they are written, case and «ё» aside), at most with
/// words of agreement around it; `None` for anything else, for a question,
/// for a no, and when two labels would fit.
pub fn option<'a>(text: &str, labels: &'a [String]) -> Option<&'a str> {
    if text.trim_end().ends_with('?') {
        return None;
    }
    // «Вариант Б» is «Б»: the word that names an option is not the option.
    let named = |text: &str| words(text).into_iter().filter(|w| !matches!(w.as_str(), "вариант" | "option")).collect::<Vec<_>>();
    let said = named(text);
    if said.iter().any(|w| NO.contains(&w.as_str())) {
        return None;
    }
    let filler = |w: &String| YES.contains(&w.as_str()) || WITH_YES.contains(&w.as_str());
    let fits = |label: &String| {
        let l = named(label);
        if l.is_empty() {
            return false;
        }
        // The label's words in a row, and nothing but agreement around them.
        (0..=said.len().saturating_sub(l.len())).any(|at| {
            said.len() >= l.len() && said[at..at + l.len()] == l[..] && said[..at].iter().chain(&said[at + l.len()..]).all(filler)
        })
    };
    let mut found = labels.iter().filter(|l| fits(l));
    match (found.next(), found.next()) {
        (Some(one), None) => Some(one.as_str()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_option_is_its_label_said_and_nothing_more() {
        let labels: Vec<String> = ["Да, как в макете", "Вариант Б", "PDF", "PNG"].map(String::from).to_vec();
        for (text, chosen) in [
            ("PDF", Some("PDF")),
            ("pdf.", Some("PDF")),
            ("Давай PDF, пожалуйста", Some("PDF")),
            ("Вариант Б", Some("Вариант Б")),
            ("Б", Some("Вариант Б")),
            ("Да, как в макете.", Some("Да, как в макете")),
            ("Да", None),
            ("PDF или PNG", None),
            ("PDF?", None),
            ("Не PDF", None),
            ("Сделай в PDF и отправь Маше", None),
            ("", None),
        ] {
            assert_eq!(option(text, &labels), chosen, "{text}");
        }
        assert_eq!(option("один", &["Один".into(), "Один".into()]), None, "two labels fit: none is chosen");
    }

    #[test]
    fn only_plain_agreement_is_a_yes() {
        for yes in ["Да.", "Да, отправляй.", "да отправляй", "Ага, отправляй", "ОК", "Подтверждаю.", "Да, конечно.", "Yes, send", "Хорошо, отправь", "Всё, отправляй", "Да, давай."] {
            assert_eq!(said(yes), Said::Yes, "{yes}");
        }
        for neither in [
            "",
            "Да, только добавь в конце спасибо.",
            "Да, отправляй Маше.",
            "А кому это уйдёт?",
            "Что там по задачам?",
            "Отправляй в другой чат",
            "Данные готовы?",
            "да да да да да",
            // A phrase cut at a pause that goes on to say more.
            "Хорошо, тогда…",
            "Да, и…",
            "Да, вот…",
            "Ок, теперь",
            "Okay, now",
            "Да, сейчас.",
            // Said to something else, or not agreement at all.
            "Да ну его",
            "Да ну",
            "Да ладно!",
            "Вот это да",
            "Ну всё, давай",
            "Ладно, давай",
            "Ладно, всё",
            "Хорошо.",
            "Давай.",
            "Ну да, конечно",
            // Questions.
            "Отправить?",
            "Можно отправить?",
            "Разрешить?",
            "Да?",
            "Отправляй?",
        ] {
            assert_eq!(said(neither), Said::Neither, "{neither}");
        }
    }

    #[test]
    fn any_no_in_it_is_a_no() {
        for (no, only) in [
            ("Нет.", true),
            ("Нет, не надо.", true),
            ("Не отправляй пока", true),
            ("Стоп", true),
            ("Да нет", true),
            ("Подожди, не отправляй", true),
            ("No, don't send", true),
            ("Нет, поменяй начало на «Привет».", false),
            ("Да, но не сейчас, а вечером", false),
            ("Погоди, а кому это?", false),
        ] {
            assert_eq!(said(no), Said::No { only }, "{no}");
        }
    }
}
