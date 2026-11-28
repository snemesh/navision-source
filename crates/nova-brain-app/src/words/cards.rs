// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the transcript's cards say: a run of steps, and the approval
//! the agent waits for, with its answer.

nova_words::phrases! {
    pub fn done(what: &str) { ru: "Выполнено {what}", en: "Done: {what}", uk: "Виконано {what}", sk: "Hotovo: {what}" }
    pub fn plan_ready() { ru: "План готов — принять?", en: "The plan is ready: accept it?", uk: "План готовий — прийняти?", sk: "Plán je hotový: prijať ho?" }
    /// An MCP server's yes-or-no question (`nova_brain::elicit`): the card's head.
    pub fn server_asks(server: &str) { ru: "Спрашивает {server}", en: "{server} asks", uk: "Питає {server}", sk: "Pýta sa {server}" }
    pub fn decline() { ru: "Отклонить", en: "Decline", uk: "Відхилити", sk: "Odmietnuť" }
    pub fn allow_agent() { ru: "Разрешить агенту?", en: "Allow the agent?", uk: "Дозволити агентові?", sk: "Povoliť agentovi?" }
    pub fn allow_agent_why(why: &str) {
        ru: "Разрешить агенту? · {why}",
        en: "Allow the agent? · {why}",
        uk: "Дозволити агентові? · {why}",
        sk: "Povoliť agentovi? · {why}",
    }
    pub fn danger(why: &str) { ru: "Опасно: {why}", en: "Dangerous: {why}", uk: "Небезпечно: {why}", sk: "Nebezpečné: {why}" }
    pub fn accept_plan() { ru: "Принять план", en: "Accept the plan", uk: "Прийняти план", sk: "Prijať plán" }
    pub fn accept_free() {
        ru: "Принять и дальше автономно",
        en: "Accept and go on alone",
        uk: "Прийняти й далі автономно",
        sk: "Prijať a ďalej samostatne",
    }
    pub fn rework() { ru: "Доработать", en: "Rework", uk: "Доопрацювати", sk: "Prepracovať" }
    pub fn plan_accepted() { ru: "План принят", en: "Plan accepted", uk: "План прийнято", sk: "Plán prijatý" }
    pub fn plan_accepted_free() {
        ru: "План принят, дальше — автономно",
        en: "Plan accepted, going on alone",
        uk: "План прийнято, далі — автономно",
        sk: "Plán prijatý, ďalej samostatne",
    }
    pub fn plan_rework() {
        ru: "План отправлен на доработку",
        en: "The plan went back for rework",
        uk: "План відправлено на доопрацювання",
        sk: "Plán išiel na prepracovanie",
    }
    pub fn allowed() { ru: "Разрешено", en: "Allowed", uk: "Дозволено", sk: "Povolené" }
    pub fn allowed_session() {
        ru: "Разрешено для этой команды",
        en: "Allowed for this command",
        uk: "Дозволено для цієї команди",
        sk: "Povolené pre tento príkaz",
    }
    /// A server's question answered by voice in a talk: the words that answered it.
    pub fn allowed_aloud(heard: &str) {
        ru: "Разрешено голосом: «{heard}»",
        en: "Allowed by voice: «{heard}»",
        uk: "Дозволено голосом: «{heard}»",
        sk: "Povolené hlasom: «{heard}»",
    }
    pub fn declined_aloud(heard: &str) {
        ru: "Отклонено голосом: «{heard}»",
        en: "Declined by voice: «{heard}»",
        uk: "Відхилено голосом: «{heard}»",
        sk: "Odmietnuté hlasom: «{heard}»",
    }
    pub fn denied() { ru: "Запрещено", en: "Denied", uk: "Заборонено", sk: "Zakázané" }
    /// A dispatcher's ask to archive (#1102): its head, buttons and answers.
    pub fn archive_ask() { ru: "Убрать в архив?", en: "Archive these?", uk: "Прибрати в архів?", sk: "Presunúť do archívu?" }
    pub fn to_archive() { ru: "В архив", en: "Archive", uk: "В архів", sk: "Do archívu" }
    pub fn keep() { ru: "Оставить", en: "Keep", uk: "Залишити", sk: "Ponechať" }
    pub fn archived() { ru: "Убрано в архив", en: "Archived", uk: "Прибрано в архів", sk: "Presunuté do archívu" }
    pub fn kept() { ru: "Оставлено", en: "Kept", uk: "Залишено", sk: "Ponechané" }
    pub fn unanswered() { ru: "Без ответа", en: "No answer", uk: "Без відповіді", sk: "Bez odpovede" }
    /// Answered in Claude's own app, where the session is published too.
    pub fn answered_in_claude() { ru: "Ответили в Claude", en: "Answered in Claude", uk: "Відповіли в Claude", sk: "Zodpovedané v Claude" }
}
