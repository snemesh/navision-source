// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An answer the user says aloud to a task by its name (#605): «Ответь
//! “да” задаче 594», «Скажи задаче «Автономность Диспетчера»: да»,
//! «Да задаче 594». The user talks with a dispatcher by voice only, away
//! from the screen; a task waits for their answer, and the dispatcher may
//! not pass their word on (`nova-agentd`'s `hub/autopilot/users_answer`):
//! its model would decide what they meant. These words are read before
//! the dispatcher hears them, by the voice and again by the service, with
//! the same closed reading:
//!
//! - which task: the words after «задаче» — its number, or its title (or
//!   the title's start) as it is written, a word's ending aside ([`names`]);
//! - what answer: the words before «задаче» (after «ответь», «скажи»…),
//!   after a «:» or «—» that follows the name, or the last words that are
//!   nothing but an answer. What the answer is, [`crate::consent`] says, as
//!   for a question read aloud: a plain yes, a no, or neither.
//!
//! Anything else is not an answer to a task: it goes to the dispatcher.

use crate::consent::{words, NO, WITH_NO, WITH_YES, YES};

/// Words that ask to pass an answer on: dropped before the answer.
const VERBS: &[&str] = &["ответь", "ответьте", "скажи", "скажите", "передай", "передайте", "answer", "tell", "reply"];

/// The word the task's name follows.
const TASK: &[&str] = &["задаче", "задача", "задачке", "task"];

/// Words between the name and the answer, or around the answer, that say
/// nothing of it: «скажи задаче 594, что я разрешаю».
const LINK: &[&str] = &["что", "я", "мы", "ей", "ему", "ответ", "ответь", "that", "i"];

/// Words that only point at a number: «задаче номер 594».
const NUMBER: &[&str] = &["номер", "no", "number"];

/// An answer said to a task by its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Addressed {
    /// The words that name the task, lower case.
    pub name: Vec<String>,
    /// The answer's words, joined, for [`crate::consent::said`] or
    /// [`crate::consent::option`].
    pub answer: String,
}

/// Whether word `w` may be part of an answer.
fn answers(w: &str) -> bool {
    [YES, NO, WITH_YES, WITH_NO, LINK].iter().any(|list| list.contains(&w))
}

/// The answer in `text` and the task it is said to; `None`: the words do
/// not pass an answer to a task by its name.
pub fn parse(text: &str) -> Option<Addressed> {
    let all = words(text);
    let mark = all.iter().position(|w| TASK.contains(&w.as_str()))?;
    let head: Vec<&String> = all[..mark].iter().filter(|w| !VERBS.contains(&w.as_str())).collect();
    let rest = &all[mark + 1..];
    // «… задаче 594: да» — a mark in the text after the word «задаче».
    let after_mark = text.to_lowercase().replace('ё', "е");
    let split = TASK.iter().filter_map(|t| after_mark.find(t).map(|at| at + t.len())).min().and_then(|from| {
        after_mark[from..].find([':', '—']).map(|at| (words(&after_mark[from..from + at]), words(&after_mark[from + at..])))
    });
    let (name, answer): (Vec<String>, Vec<String>) = match split {
        Some((name, answer)) if !name.is_empty() && !answer.is_empty() => (name, answer),
        // Before the name only an answer is said («ответь да задаче…»): «не отвечай пока задаче 594»
        // is a word to the dispatcher, not a no to the task.
        _ if !head.is_empty() && !head.iter().all(|w| answers(w)) => return None,
        _ if !head.is_empty() => (rest.to_vec(), head.into_iter().cloned().collect()),
        _ => {
            let tail = rest.iter().rev().take_while(|w| answers(w)).count();
            (rest[..rest.len() - tail].to_vec(), rest[rest.len() - tail..].to_vec())
        }
    };
    // «…, что я разрешаю»: what links the name to the answer is neither.
    let name: Vec<String> = trim(name);
    let answer: Vec<String> = answer.into_iter().filter(|w| !LINK.contains(&w.as_str())).collect();
    (!name.is_empty() && !answer.is_empty()).then(|| Addressed { name, answer: answer.join(" ") })
}

/// The name without the link words that end it.
fn trim(mut name: Vec<String>) -> Vec<String> {
    while name.last().is_some_and(|w| LINK.contains(&w.as_str())) {
        name.pop();
    }
    name
}

/// Whether words `a` and `b` are one word with another ending: «автономности»
/// is «автономность». Short words are equal or not.
fn same_word(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let shorter = a.len().min(b.len());
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    shorter >= 4 && common >= 4 && common + 2 >= shorter
}

/// Whether `name` names the task numbered `id` and titled `title`: its
/// number, or the start of its title, word by word.
pub fn names(name: &[String], id: u64, title: &str) -> bool {
    let name: Vec<&String> = name.iter().skip_while(|w| NUMBER.contains(&w.as_str())).collect();
    if let [one] = &name[..] {
        if one.parse::<u64>().is_ok() {
            return *one == &id.to_string();
        }
    }
    let title = words(title);
    !name.is_empty() && name.len() <= title.len() && name.iter().zip(&title).all(|(n, t)| same_word(n, t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::consent::{said, Said};

    fn answer(text: &str) -> Option<(String, Said)> {
        parse(text).map(|a| (a.name.join(" "), said(&a.answer)))
    }

    #[test]
    fn the_task_and_the_answer_are_read_off_the_words() {
        for (text, name, s) in [
            ("Ответь «да» задаче 594.", "594", Said::Yes),
            ("Ответь да задаче номер 594", "номер 594", Said::Yes),
            ("Скажи задаче «Автономность Диспетчера»: да, разрешаю.", "автономность диспетчера", Said::Yes),
            ("Передай задаче автономность — нет, поменяй заголовок", "автономность", Said::No { only: false }),
            ("Да задаче 594", "594", Said::Yes),
            ("Задаче 594 — да.", "594", Said::Yes),
            ("Ответь задаче 594 да", "594", Said::Yes),
            ("Скажи задаче автономность диспетчера, что я разрешаю", "автономность диспетчера", Said::Yes),
            ("Ответь задаче 594: да, только потом", "594", Said::Neither),
            ("Ответь задаче 594: сделай вариант Б", "594", Said::Neither),
        ] {
            assert_eq!(answer(text), Some((name.to_string(), s)), "{text}");
        }
    }

    #[test]
    fn words_that_pass_no_answer_to_a_task_are_not_one() {
        for text in [
            "Да", "Да, конечно, разрешаю.", "Что там с задачей 594?", "Ответь задаче", "Ответь да", "Задаче 594 нужно больше времени",
            "Не отвечай пока задаче 594", "Подожди отвечать задаче 594",
        ] {
            assert!(parse(text).as_ref().is_none_or(|a| said(&a.answer) != Said::Yes), "{text}: {:?}", parse(text));
        }
        for text in ["Не отвечай пока задаче 594", "Подожди отвечать задаче 594"] {
            assert_eq!(parse(text), None, "a word to the dispatcher, not a no to the task: {text}");
        }
    }

    #[test]
    fn a_task_is_named_by_its_number_or_its_titles_start() {
        let w = |s: &str| words(s);
        let title = "Автономность Диспетчера: починка зависаний";
        assert!(names(&w("594"), 594, title));
        assert!(names(&w("номер 594"), 594, title));
        assert!(!names(&w("595"), 594, title));
        assert!(names(&w("автономность диспетчера"), 594, title));
        assert!(names(&w("автономности диспетчера"), 594, title), "another ending");
        assert!(names(&w("автономность"), 594, title));
        assert!(!names(&w("диспетчера"), 594, title), "not its start");
        assert!(!names(&w("автономность модели"), 594, title));
        assert!(!names(&w("автономность диспетчера починка зависаний и ещё"), 594, title), "longer than the title");
        assert!(!names(&[], 594, title));
    }
}
