// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the cards of what waits for the user say: subtasks' cards (`ui::waiting`)
//! and the shown chat's own question in words (`ui::asked`).

nova_words::phrases! {
    /// The head of a waiting subtask's card in its parent's chat (`ui::waiting`, #1782).
    pub fn task_waits(task: &str) {
        ru: "Задача «{task}» ждёт вашего ответа",
        en: "Task «{task}» waits for you",
        uk: "Завдання «{task}» чекає на вашу відповідь",
        sk: "Úloha «{task}» čaká na vás",
    }
    /// The head of the card of the chat's own voice — its companion, a dispatcher's secretary (#2846).
    pub fn voice_waits() {
        ru: "Голос ждёт вашего разрешения",
        en: "The voice waits for your permission",
        uk: "Голос чекає на ваш дозвіл",
        sk: "Hlas čaká na vaše povolenie",
    }
    /// Which of the waiting tasks' cards is shown; a press shows the next.
    pub fn of(at: usize, n: usize) { ru: "{at} из {n} ›", en: "{at} of {n} ›", uk: "{at} з {n} ›", sk: "{at} z {n} ›" }
    /// Over what a task asks to do.
    pub fn asks_leave() { ru: "Просит разрешения", en: "Asks for permission", uk: "Просить дозволу", sk: "Žiada o povolenie" }
    /// Over a task's question in words.
    pub fn asks_in_words() { ru: "Спрашивает", en: "Asks", uk: "Питає", sk: "Pýta sa" }
    /// The composer's next message answers the task.
    pub fn in_words() { ru: "Ответить своими словами", en: "Answer in your words", uk: "Відповісти своїми словами", sk: "Odpovedať vlastnými slovami" }
    /// The composer's placeholder meanwhile.
    pub fn to_task(task: &str) {
        ru: "Ответ задаче «{task}»…",
        en: "Your answer to task «{task}»…",
        uk: "Відповідь завданню «{task}»…",
        sk: "Odpoveď úlohe «{task}»…",
    }
    /// It no longer does.
    pub fn in_words_cancel() {
        ru: "Пишете задаче · Отменить",
        en: "Writing to the task · Cancel",
        uk: "Пишете завданню · Скасувати",
        sk: "Píšete úlohe · Zrušiť",
    }
    pub fn open() { ru: "Открыть", en: "Open", uk: "Відкрити", sk: "Otvoriť" }
    /// «Открыть» to a screen reader and an agent: whose chat it opens (#1795).
    pub fn open_task(task: &str) { ru: "Открыть задачу «{task}»", en: "Open task «{task}»", uk: "Відкрити завдання «{task}»", sk: "Otvoriť úlohu «{task}»" }
    /// Over the shown chat's own question in words (`ui::asked`).
    pub fn asked_head() {
        ru: "Чат ждёт вашего ответа на вопрос:",
        en: "The chat waits for your answer to:",
        uk: "Чат чекає на вашу відповідь на питання:",
        sk: "Chat čaká na vašu odpoveď na otázku:",
    }
    /// Its button: the wait goes, the agent hears nothing.
    pub fn not_a_question() { ru: "Это не вопрос", en: "Not a question", uk: "Це не питання", sk: "Nie je to otázka" }
}
