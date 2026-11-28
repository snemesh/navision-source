// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a dispatcher's secretary is named and hears of the dispatcher (`hub/secretary.rs`): its model reads these
//! lines as its news, and says to the person what they carry in its own words.

use nova_agent::tell::Kind;

nova_words::phrases! {
    /// The secretary in the service's own list: «Секретарь · <диспетчер>».
    pub fn title(dispatcher: &str) {
        ru: "Секретарь · {dispatcher}", en: "Secretary · {dispatcher}", uk: "Секретар · {dispatcher}", sk: "Sekretárka · {dispatcher}"
    }

    pub fn told_result(text: &str) {
        ru: "Диспетчер просит сказать человеку (итог): {text}",
        en: "The dispatcher asks you to tell the person (a result): {text}",
        uk: "Диспетчер просить сказати людині (підсумок): {text}",
        sk: "Dispečer žiada povedať človeku (výsledok): {text}",
    }

    pub fn told_question(text: &str) {
        ru: "Диспетчер просит спросить человека (нужно его решение): {text}",
        en: "The dispatcher asks you to ask the person (their decision is needed): {text}",
        uk: "Диспетчер просить запитати людину (потрібне її рішення): {text}",
        sk: "Dispečer žiada opýtať sa človeka (treba jeho rozhodnutie): {text}",
    }

    pub fn told_urgent(text: &str) {
        ru: "Диспетчер просит сказать человеку срочно: {text}",
        en: "The dispatcher asks you to tell the person at once: {text}",
        uk: "Диспетчер просить сказати людині терміново: {text}",
        sk: "Dispečer žiada povedať človeku hneď: {text}",
    }

    /// The dispatcher's answer to what the secretary passed on.
    pub fn answered(text: &str) {
        ru: "Диспетчер ответил на переданное: «{text}»",
        en: "The dispatcher answered what was passed on: «{text}»",
        uk: "Диспетчер відповів на передане: «{text}»",
        sk: "Dispečer odpovedal na odovzdané: «{text}»",
    }

    pub fn answered_nothing() {
        ru: "Диспетчер принял переданное и ничего не ответил.",
        en: "The dispatcher took what was passed on and answered nothing.",
        uk: "Диспетчер прийняв передане і нічого не відповів.",
        sk: "Dispečer prijal odovzdané a nič neodpovedal.",
    }
}

/// What `tell_user` answers the dispatcher: its model reads it, in its tools' language.
pub fn passed_tell() -> &'static str {
    "Passed to your secretary, who talks with the user now: they hear it when it fits the talk."
}

/// The same when nobody talks with the secretary: what the dispatcher believes was heard must be what was.
pub fn unheard_tell() -> &'static str {
    "Nobody talks with your secretary now: the user has not heard this; your chat keeps it. When they talk to you \
     themselves, tell it if it still matters."
}

/// What the dispatcher's `tell_user` of `kind` brings its secretary.
pub fn told(kind: Kind, text: &str) -> String {
    match kind {
        Kind::Result => told_result(text),
        Kind::Question => told_question(text),
        Kind::Urgent => told_urgent(text),
    }
}

/// Ahead of the secretary's next message: the thoughts `items` of the dispatcher's news the person did not hear.
pub fn not_heard(items: &str) -> String {
    format!(
        "[NovaOS: of the Dispatcher's news the user has not heard yet: {items} Once you answered what they said, tell \
         these, briefly and each with its mark — the one you were cut off in with what they missed of it as whole words, \
         not again from its start — unless they said stop or that they do not need it.]"
    )
}

/// Thought `mark` (`text`) the secretary was cut off in, the person having heard `heard` of it.
pub fn cut_thought(mark: &str, text: &str, heard: &str) -> String {
    format!("{mark} {text} (you were cut off in this one; they heard of it: «{heard}»)")
}

/// The secretary's turn ended without the thoughts `items` it was brought in it: told back once.
pub fn skipped(items: &str) -> String {
    format!("You have not told the user these thoughts of the Dispatcher's news: {items} Tell them now, briefly, each with its mark.")
}
