// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the service says of the decisions that wait for the person
//! (`hub/decisions`): a dispatcher's model reads these in its updates.

nova_words::phrases! {
    /// A chat the person started themselves waits for them: after its line.
    pub fn users_chat() {
        ru: "это чат человека, не твоя задача: скажи ему, что чат ждёт и с чем; решает только он",
        en: "it is the person's own chat, not your task: tell them it waits and with what; only they decide",
        uk: "це чат людини, не твоя задача: скажи їй, що чат чекає і з чим; вирішує лише вона",
        sk: "je to chat človeka, nie tvoja úloha: povedz mu, že chat čaká a s čím; rozhoduje len on",
    }
    /// A chat on another model server than the dispatcher's waits: its words stay there.
    pub fn waits_elsewhere() {
        ru: "ждёт человека; чат идёт на другом сервере модели, его слова остаются там — скажи только, что он ждёт",
        en: "waits for the person; it runs on another model server and its words stay there — say only that it waits",
        uk: "чекає людину; чат іде на іншому сервері моделі, його слова лишаються там — скажи лише, що він чекає",
        sk: "čaká na človeka; beží na inom serveri modelu a jeho slová ostávajú tam — povedz len, že čaká",
    }
    /// The same, as the quick voice of a talk is told it (`hub/quick/known.rs`): no title, no words.
    pub fn waits_apart() {
        ru: "один чат на другом сервере модели ждёт человека",
        en: "a chat on another model server waits for the person",
        uk: "один чат на іншому сервері моделі чекає людину",
        sk: "jeden chat na inom serveri modelu čaká na človeka",
    }
    /// A card the service's fall took: what it asked is not known.
    pub fn card_lost_unknown() {
        ru: "Карточка осталась без ответа: служба агентов упала, пока чат ждал вас. Напишите в чат, чтобы продолжить.",
        en: "The card was left unanswered: the agent service fell while the chat waited for you. Write to the chat to go on.",
        uk: "Картка лишилася без відповіді: служба агентів упала, поки чат чекав вас. Напишіть у чат, щоб продовжити.",
        sk: "Karta zostala bez odpovede: služba agentov spadla, kým chat na vás čakal. Napíšte do chatu a pokračuje sa.",
    }
    /// A round tells a wait again: how many rounds told it before.
    pub fn told_before(times: u32) {
        ru: "человеку об этом уже сказано в обходах: {times}; повтори один раз, а если он сказал «позже» — отложи (ask_later)",
        en: "the person was told of it in rounds before: {times}; say it again once, and if they said «later», put it off (ask_later)",
        uk: "людині про це вже сказано в обходах: {times}; повтори один раз, а якщо вона сказала «пізніше» — відклади (ask_later)",
        sk: "človeku to už bolo povedané v obchôdzkach: {times}; zopakuj to krátko raz, a ak povedal «neskôr», odlož to (ask_later)",
    }
    /// A wait the person put off is back: its time came.
    pub fn back_from_later() {
        ru: "отложенное время вышло, решение всё ещё ждёт",
        en: "the time it was put off for is over, the decision still waits",
        uk: "відкладений час минув, рішення досі чекає",
        sk: "čas odkladu uplynul, rozhodnutie stále čaká",
    }
    /// A card went with its agent before anyone answered it: what it asked.
    pub fn card_lost(what: &str) {
        ru: "Карточка осталась без ответа (агент остановился): {what}. Напишите в чат, чтобы продолжить.",
        en: "The card was left unanswered (the agent stopped): {what}. Write to the chat to go on.",
        uk: "Картка лишилася без відповіді (агент зупинився): {what}. Напишіть у чат, щоб продовжити.",
        sk: "Karta zostala bez odpovede (agent sa zastavil): {what}. Napíšte do chatu a pokračuje sa.",
    }
    /// Why a dispatcher may not put off a session that waits for nobody.
    pub fn nothing_to_defer(id: u64) {
        ru: "чат {id} не ждёт решения человека: откладывать нечего",
        en: "session {id} does not wait for the person's decision: nothing to put off",
        uk: "чат {id} не чекає рішення людини: відкладати нічого",
        sk: "chat {id} nečaká na rozhodnutie človeka: niet čo odložiť",
    }
    /// «Это не вопрос» for a session with no question in words: nothing to take back.
    pub fn no_question(id: u64) {
        ru: "чат {id} не ждёт ответа словами: снимать нечего",
        en: "session {id} waits for no answer in words: nothing to take back",
        uk: "чат {id} не чекає відповіді словами: знімати нічого",
        sk: "chat {id} nečaká na odpoveď slovami: niet čo zrušiť",
    }
}
