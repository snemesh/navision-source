// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The words an answer puts to the person with, sorted by how sure they
//! are, and the marks of a step in instructions: one list for the reading
//! of a question ([`super::read`]) and of what is left to a person
//! (`close_check::left`).
//!
//! Before #1612 every word here was one list, and any of them asked for
//! sure. But an imperative is not a question: «пока агент рассуждает,
//! скажите что-то новое» is a step of a manual check the person makes some
//! day, and a list of words cannot tell it from «скажите, вливать?». So the
//! words that wait for the person ([`WAITS`], [`YOURS`]) ask for sure;
//! a request ([`REQUESTS`]) asks for sure only with a question to answer
//! in it (a question mark, «ли», «какой», «which»); a request in a step of
//! instructions ([`is_item`], [`STEP`]) asks nothing; any other is a doubt
//! for the service model.

/// The decision left to the person: it waits for them when an answer ends
/// with it, and keeps a chat open when its answer says it.
pub(in crate::hub) const YOURS: &[&str] = &[
    "решение за вами", "решать вам", "выбор за вами", "на ваше усмотрение", "требуется ваш", "нужно ваше", "нужен ваш", "нужна ваша",
    "your call", "your decision",
];

/// Words that wait for the person's answer, decision or go-ahead.
pub(super) const WAITS: &[&str] = &[
    "решаете вы", "вам решать", "после вашего подтвержд", "после вашего соглас", "жду вашего", "жду ваших", "жду твоего", "жду решения",
    "жду ответа", "жду подтвержд", "жду указани", "жду команд", "жду отмашк", "жду согласи", "нужны ваши", "ваше решение", "ваш выбор",
    "как поступ", "какой вариант", "какой из вариантов", "согласны ли", "вы согласны", "waiting for your", "await your", "awaiting your",
    "need your", "needs your", "your approval", "your confirmation",
];

/// A request to the person: an imperative, which is also how a step of
/// instructions is written.
pub(super) const REQUESTS: &[&str] = &[
    "скажите", "подскажите", "дайте знать", "дайте команду", "сообщите", "напишите, ", "подтвердите", "выберите", "решите", "let me know",
    "please confirm", "please decide", "please choose", "please advise", "tell me whether", "tell me which",
];

/// A question to answer in a request («скажите, нужно ли…», «let me know
/// which…»): the request waits for that answer.
pub(super) const CHOICE: &[&str] = &[
    " ли ", " ли,", "какой", "какая", "какое", "какие", "какую", "каким", "который", "которая", "которое", "что делать", " which ",
    " whether ",
];

/// A step of instructions: what comes after it, or what it should give
/// («…, затем нажмите», «ответ должен прерваться», «✅ …»).
pub(super) const STEP: &[&str] = &[
    "затем", "потом ", "после этого", "после чего", " должен", " должна", " должно", " должны", "✅", "❌", " then ", " should see",
    " you should ",
];

/// An item of a list: «- …», «* …», «• …», «1. …», «1) …».
pub(in crate::hub) fn is_item(line: &str) -> bool {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    line.starts_with("- ") || line.starts_with("* ") || line.starts_with("• ") || (digits > 0 && line[digits..].starts_with(['.', ')']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_in_one_list_only() {
        let lists = [YOURS, WAITS, REQUESTS];
        for (i, list) in lists.iter().enumerate() {
            for w in *list {
                let others = lists.iter().enumerate().filter(|(k, l)| *k != i && l.contains(w)).count();
                assert_eq!(others, 0, "{w}");
            }
        }
    }

    #[test]
    fn items_of_a_list() {
        for item in ["- шаг", "* шаг", "• шаг", "1. шаг", "12) шаг"] {
            assert!(is_item(item), "{item}");
        }
        for line in ["шаг", "1 шаг", "-шаг", "2026 год"] {
            assert!(!is_item(line), "{line}");
        }
    }
}
