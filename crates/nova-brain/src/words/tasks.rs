// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the sidebar and the «Задачи» page say of chats and tasks: their
//! groups, where they came from, how far they got and how long ago.

use nova_words::lang::{Forms, Text};

/// The groups by day, «Сейчас» first.
const DAYS: [Text; 5] = [
    Text { ru: "Сейчас", en: "Now", uk: "Зараз", sk: "Teraz" },
    Text { ru: "Сегодня", en: "Today", uk: "Сьогодні", sk: "Dnes" },
    Text { ru: "Вчера", en: "Yesterday", uk: "Учора", sk: "Včera" },
    Text { ru: "На этой неделе", en: "This week", uk: "Цього тижня", sk: "Tento týždeň" },
    Text { ru: "Раньше", en: "Earlier", uk: "Раніше", sk: "Skôr" },
];

/// The groups by day, «Сейчас» first, in the current language.
pub fn days() -> [&'static str; 5] {
    DAYS.map(|d| d.get())
}

const TASKS: Forms = Forms { ru: ["задача", "задачи", "задач"], en: ["task", "tasks"], uk: ["задача", "задачі", "задач"], sk: ["úloha", "úlohy", "úloh"] };

/// «3 задачи».
pub fn tasks(n: usize) -> String {
    TASKS.count(n)
}

nova_words::phrases! {
    /// The head of the chats about the machine itself.
    pub fn system() { ru: "Система", en: "System", uk: "Система", sk: "Systém" }
    pub fn this_computer() { ru: "этот компьютер", en: "this computer", uk: "цей комп'ютер", sk: "tento počítač" }
    pub fn tasks_working(tasks: &str, n: usize) {
        ru: "{tasks} · {n} в работе",
        en: "{tasks} · {n} working",
        uk: "{tasks} · {n} у роботі",
        sk: "{tasks} · {n} v práci",
    }
    pub fn tasks_waiting(tasks: &str, n: usize) { ru: "{tasks} · {n} ждёт", en: "{tasks} · {n} waiting", uk: "{tasks} · {n} чекає", sk: "{tasks} · {n} čaká" }

    pub fn waiting() { ru: "Ждут вас", en: "Waiting for you", uk: "Чекають на вас", sk: "Čakajú na vás" }
    pub fn working() { ru: "В работе", en: "Working", uk: "У роботі", sk: "V práci" }
    pub fn failed() { ru: "С ошибкой", en: "Failed", uk: "З помилкою", sk: "S chybou" }
    pub fn done() { ru: "Готово", en: "Done", uk: "Готово", sk: "Hotovo" }
    pub fn snoozed() { ru: "Отложено", en: "Snoozed", uk: "Відкладено", sk: "Odložené" }
    pub fn archived() { ru: "Архив", en: "Archive", uk: "Архів", sk: "Archív" }
    pub fn via_dispatcher() { ru: "через Диспетчера", en: "via the Dispatcher", uk: "через Диспетчера", sk: "cez Dispečera" }
    pub fn your_chat() { ru: "ваш чат", en: "your chat", uk: "ваш чат", sk: "váš chat" }
    pub fn subtask() { ru: "подзадача", en: "subtask", uk: "підзадача", sk: "podúloha" }
    /// A task whose turn is over while its subtasks go on.
    pub fn waits_subtasks(working: usize, waiting: usize) {
        ru: "Ждёт подзадачи: в работе {working}, ждут вас {waiting}",
        en: "Waiting for its subtasks: {working} working, {waiting} waiting for you",
        uk: "Чекає підзадачі: у роботі {working}, чекають на вас {waiting}",
        sk: "Čaká na podúlohy: v práci {working}, čakajú na vás {waiting}",
    }
    pub fn waits_subtasks_working(working: usize) {
        ru: "Ждёт подзадачи: в работе {working}",
        en: "Waiting for its subtasks: {working} working",
        uk: "Чекає підзадачі: у роботі {working}",
        sk: "Čaká na podúlohy: v práci {working}",
    }
    pub fn on_subscription(cli: &str) { ru: "{cli} · подписка", en: "{cli} · subscription", uk: "{cli} · підписка", sk: "{cli} · predplatné" }
    pub fn waits_approval(what: &str) {
        ru: "ждёт разрешения: {what}",
        en: "waiting for approval: {what}",
        uk: "чекає дозволу: {what}",
        sk: "čaká na povolenie: {what}",
    }
    pub fn asks(question: &str) {
        ru: "ждёт вашего ответа: {question}",
        en: "waiting for your answer: {question}",
        uk: "чекає вашої відповіді: {question}",
        sk: "čaká na vašu odpoveď: {question}",
    }
    pub fn waits_answer() { ru: "ждёт вашего ответа", en: "waiting for your answer", uk: "чекає вашої відповіді", sk: "čaká na vašu odpoveď" }
    pub fn own_server() { ru: "свой сервер", en: "your server", uk: "свій сервер", sk: "vlastný server" }
    pub fn queued(on: &str) {
        ru: "ждёт, пока освободится {on}",
        en: "waiting for {on} to be free",
        uk: "чекає, поки звільниться {on}",
        sk: "čaká, kým sa uvoľní {on}",
    }
    /// A task the subscription's limit stopped, which goes on by itself.
    pub fn after_limit() {
        ru: "остановил лимит подписки — продолжит сама после сброса",
        en: "stopped by the subscription's limit — goes on by itself after the reset",
        uk: "зупинив ліміт підписки — продовжить сама після скидання",
        sk: "zastavil ju limit predplatného — pokračuje sama po obnovení",
    }
    pub fn plan_at(done: u32, total: u32, step: &str) {
        ru: "План {done}/{total} · {step}",
        en: "Plan {done}/{total} · {step}",
        uk: "План {done}/{total} · {step}",
        sk: "Plán {done}/{total} · {step}",
    }
    pub fn plan(done: u32, total: u32) { ru: "План {done}/{total}", en: "Plan {done}/{total}", uk: "План {done}/{total}", sk: "Plán {done}/{total}" }
    pub fn stopped() { ru: "Остановлена", en: "Stopped", uk: "Зупинена", sk: "Zastavená" }
    pub fn stopped_after(said: &str) { ru: "Остановлена · {said}", en: "Stopped · {said}", uk: "Зупинена · {said}", sk: "Zastavená · {said}" }
    pub fn works() { ru: "работает", en: "working", uk: "працює", sk: "pracuje" }
    pub fn error(what: &str) { ru: "Ошибка: {what}", en: "Error: {what}", uk: "Помилка: {what}", sk: "Chyba: {what}" }
    pub fn just_now() { ru: "сейчас", en: "now", uk: "зараз", sk: "teraz" }
    pub fn minutes(n: i64) { ru: "{n} мин", en: "{n} min", uk: "{n} хв", sk: "{n} min" }
    pub fn hours(n: i64) { ru: "{n} ч", en: "{n} h", uk: "{n} год", sk: "{n} h" }
    pub fn days_ago(n: i64) { ru: "{n} д", en: "{n} d", uk: "{n} д", sk: "{n} d" }
}
