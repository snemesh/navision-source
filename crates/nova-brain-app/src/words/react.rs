// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reactions on a fragment of the chat: the bar's buttons by name and the
//! chips that stay in the transcript, as screen readers and agents read them.

use nova_brain::react::Mood;

nova_words::phrases! {
    pub fn like(emoji: &str) {
        ru: "Реакция {emoji}: нравится",
        en: "React {emoji}: I like it",
        uk: "Реакція {emoji}: подобається",
        sk: "Reakcia {emoji}: páči sa mi",
    }
    pub fn dislike(emoji: &str) {
        ru: "Реакция {emoji}: не нравится",
        en: "React {emoji}: I don't like it",
        uk: "Реакція {emoji}: не подобається",
        sk: "Reakcia {emoji}: nepáči sa mi",
    }
    pub fn doubt(emoji: &str) {
        ru: "Реакция {emoji}: сомневаюсь",
        en: "React {emoji}: not sure",
        uk: "Реакція {emoji}: сумніваюся",
        sk: "Reakcia {emoji}: nie som si istý",
    }
    /// The user's turn that is a reaction, read aloud.
    pub fn reacted(emoji: &str, quote: &str) {
        ru: "Ваша реакция {emoji} на «{quote}»",
        en: "Your reaction {emoji} to «{quote}»",
        uk: "Ваша реакція {emoji} на «{quote}»",
        sk: "Vaša reakcia {emoji} na «{quote}»",
    }
    /// The chips under an answer, read aloud.
    pub fn reactions(emoji: &str) { ru: "Реакции: {emoji}", en: "Reactions: {emoji}", uk: "Реакції: {emoji}", sk: "Reakcie: {emoji}" }
}

/// The bar's button of `emoji`, by its mood.
pub fn button(emoji: &str) -> String {
    match nova_brain::react::mood_of(emoji) {
        Mood::Approve => like(emoji),
        Mood::Disapprove => dislike(emoji),
        Mood::Unclear => doubt(emoji),
    }
}
