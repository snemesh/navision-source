// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a voice talk says of its own when the agent stops on a card the
//! person must answer ([`crate::cards`]): the window's «Разговор» beside
//! the window, and the phone's streamed talk, which the person may hear far
//! from it (`nova-agentd` `phone/owner/run/talk/waiting.rs`). Both open the
//! same way; the phone also names what is asked, since its card may not be
//! in sight.

nova_words::phrases! {
    /// What the agent asking for permission sounds like in the window's talk.
    pub fn approval() {
        ru: "Нужно ваше разрешение: посмотрите в окне.",
        en: "Your permission is needed: look at the window.",
        uk: "Потрібен ваш дозвіл: подивіться у вікно.",
        sk: "Je potrebné vaše povolenie: pozrite sa do okna.",
    }
    /// The same on the phone: what is asked (a command as typed, a file to
    /// change), and that its card is on the screen.
    pub fn waits(what: &str) {
        ru: "Нужно ваше разрешение: {what}. Карточка на экране.",
        en: "Your permission is needed: {what}. The card is on the screen.",
        uk: "Потрібен ваш дозвіл: {what}. Картка на екрані.",
        sk: "Je potrebné vaše povolenie: {what}. Karta je na obrazovke.",
    }
    /// The same when nothing can be named of what is asked.
    pub fn waits_card() {
        ru: "Нужно ваше разрешение: карточка на экране.",
        en: "Your permission is needed: the card is on the screen.",
        uk: "Потрібен ваш дозвіл: картка на екрані.",
        sk: "Je potrebné vaše povolenie: karta je na obrazovke.",
    }
    /// The agent asks the person a question with a card (its options are on it).
    pub fn waits_question() {
        ru: "У меня вопрос — он на экране.",
        en: "I have a question — it is on the screen.",
        uk: "У мене питання — воно на екрані.",
        sk: "Mám otázku — je na obrazovke.",
    }
    /// Several questions on one card.
    pub fn waits_questions() {
        ru: "У меня вопросы — они на экране.",
        en: "I have questions — they are on the screen.",
        uk: "У мене питання — вони на екрані.",
        sk: "Mám otázky — sú na obrazovke.",
    }
}
