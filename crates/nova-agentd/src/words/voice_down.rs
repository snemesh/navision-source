// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the service says in a voice's place when the voice could not answer (`hub/voice_down.rs`): the person hears
//! and reads it instead of silence. The service's own notices, like its cards' questions: no model words them.

nova_words::phrases! {
    /// Why: the subscription's limit, which starts over at `at`.
    pub fn limit_until(at: &str) {
        ru: "лимит подписки исчерпан до {at}",
        en: "the subscription's limit is used up until {at}",
        uk: "ліміт підписки вичерпано до {at}",
        sk: "limit predplatného je vyčerpaný do {at}",
    }

    /// Why: the subscription's limit, its reset not known.
    pub fn limit() {
        ru: "лимит подписки исчерпан",
        en: "the subscription's limit is used up",
        uk: "ліміт підписки вичерпано",
        sk: "limit predplatného je vyčerpaný",
    }

    /// The voice goes on with the other agent «Роли» name for it, and answers there.
    pub fn moved(why: &str, agent: &str) {
        ru: "Голос не смог ответить: {why}. Перехожу на {agent}, как задано в «Ролях», и отвечу оттуда.",
        en: "The voice could not answer: {why}. I go on with {agent}, as «Roles» say, and answer from there.",
        uk: "Голос не зміг відповісти: {why}. Переходжу на {agent}, як задано в «Ролях», і відповім звідти.",
        sk: "Hlas nemohol odpovedať: {why}. Prechádzam na {agent}, ako určujú «Roly», a odpoviem odtiaľ.",
    }

    /// The person's words went to the dispatcher itself.
    pub fn passed_to_dispatcher(why: &str) {
        ru: "Голос не смог ответить: {why}. Ваши слова переданы Диспетчеру, его ответ будет в чате.",
        en: "The voice could not answer: {why}. Your words went to the dispatcher; its answer will be in the chat.",
        uk: "Голос не зміг відповісти: {why}. Ваші слова передано Диспетчеру, його відповідь буде в чаті.",
        sk: "Hlas nemohol odpovedať: {why}. Vaše slová dostal Dispečer, jeho odpoveď bude v chate.",
    }

    /// The person's words went to the chat's own agent.
    pub fn passed_to_chat(why: &str) {
        ru: "Голос не смог ответить: {why}. Ваши слова переданы в чат, ответ будет там.",
        en: "The voice could not answer: {why}. Your words went to the chat; the answer will be there.",
        uk: "Голос не зміг відповісти: {why}. Ваші слова передано в чат, відповідь буде там.",
        sk: "Hlas nemohol odpovedať: {why}. Vaše slová išli do chatu, odpoveď bude tam.",
    }

    /// Nothing could be passed on: the words stay in the chat for the person to type.
    pub fn kept(why: &str) {
        ru: "Голос не смог ответить: {why}. Ваши слова остались в чате: напишите их там текстом.",
        en: "The voice could not answer: {why}. Your words are kept in the chat: type them there.",
        uk: "Голос не зміг відповісти: {why}. Ваші слова залишились у чаті: напишіть їх там текстом.",
        sk: "Hlas nemohol odpovedať: {why}. Vaše slová zostali v chate: napíšte ich tam.",
    }

    /// Why, when the CLI told nothing.
    pub fn unknown() {
        ru: "агент завершил ход с ошибкой",
        en: "the agent's turn ended with an error",
        uk: "агент завершив хід з помилкою",
        sk: "agent ukončil ťah s chybou",
    }
}
