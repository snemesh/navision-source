// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What talk says aloud of its own, and the words that stand for what is
//! not read aloud.

pub use nova_words::speech::{code, code_shown, link, table_shown, text_shown};

nova_words::phrases! {
    /// A dispatcher's task's permission card, read aloud in a talk with the dispatcher
    /// off autopilot (#1782): which task and what it would do.
    pub fn task_asks_leave(task: &str, what: &str) {
        ru: "Задача «{task}» просит разрешения: {what}. Разрешить?",
        en: "Task «{task}» asks for permission: {what}. Allow it?",
        uk: "Завдання «{task}» просить дозволу: {what}. Дозволити?",
        sk: "Úloha «{task}» žiada o povolenie: {what}. Povoliť?",
    }
    /// A dispatcher's task's question with options, read aloud the same way: the options
    /// are named so they can be said back.
    pub fn task_asks_which(task: &str, question: &str, options: &str) {
        ru: "Задача «{task}» спрашивает: {question} Варианты: {options}.",
        en: "Task «{task}» asks: {question} Options: {options}.",
        uk: "Завдання «{task}» питає: {question} Варіанти: {options}.",
        sk: "Úloha «{task}» sa pýta: {question} Možnosti: {options}.",
    }
    /// A dispatcher's task's question in words, read aloud (#605): the service's words, not a retelling.
    pub fn task_asks_words(task: &str, question: &str) {
        ru: "Задача «{task}» спрашивает: {question}",
        en: "Task «{task}» asks: {question}",
        uk: "Завдання «{task}» питає: {question}",
        sk: "Úloha «{task}» sa pýta: {question}",
    }
    /// The service wrote the answer said aloud for the task: the first stage, nothing more.
    pub fn task_answer_written(task: &str) {
        ru: "Записал ваш ответ для задачи «{task}».",
        en: "Your answer for task «{task}» is written down.",
        uk: "Записав вашу відповідь для завдання «{task}».",
        sk: "Vašu odpoveď pre úlohu «{task}» som zapísal.",
    }
    /// The task's agent went on with that answer: the second stage.
    pub fn task_answer_taken(task: &str) {
        ru: "Задача «{task}» взяла ответ и продолжает.",
        en: "Task «{task}» took the answer and goes on.",
        uk: "Завдання «{task}» взяло відповідь і продовжує.",
        sk: "Úloha «{task}» prevzala odpoveď a pokračuje.",
    }
    /// The service did not take the answer: the question changed, was answered, or is gone.
    pub fn task_answer_refused(task: &str) {
        ru: "Задача «{task}» ответ не получила: вопрос уже другой или на него ответили.",
        en: "Task «{task}» did not get the answer: the question changed or was answered.",
        uk: "Завдання «{task}» відповіді не отримало: питання вже інше або на нього відповіли.",
        sk: "Úloha «{task}» odpoveď nedostala: otázka je iná alebo už bola zodpovedaná.",
    }
    /// The answer said aloud did not reach the service, or it did not take the words.
    pub fn task_answer_not_written(task: &str) {
        ru: "Ответ для задачи «{task}» не записан: ответьте в её чате или повторите.",
        en: "The answer for task «{task}» is not written down: answer in its chat or say it again.",
        uk: "Відповідь для завдання «{task}» не записана: дайте її в чаті завдання або повторіть.",
        sk: "Odpoveď pre úlohu «{task}» nie je zapísaná: odpovedzte v jej chate alebo ju zopakujte.",
    }
    /// A waiting task named whose question is not one to answer by voice.
    pub fn task_not_aloud(task: &str) {
        ru: "На вопрос задачи «{task}» голосом не ответить: согласие на текст даётся на её карточке с этим текстом или в её чате.",
        en: "Task «{task}»'s question cannot be answered by voice: consent to a text is given on its card with that text, or in its chat.",
        uk: "На питання завдання «{task}» голосом не відповісти: згода на текст дається на його картці з цим текстом або в його чаті.",
        sk: "Na otázku úlohy «{task}» sa nedá odpovedať hlasom: súhlas s textom sa dáva na jej karte s týmto textom alebo v jej chate.",
    }
    /// Words that name a task fit several waiting ones: which.
    pub fn task_which(tasks: &str) {
        ru: "Подходят несколько задач: {tasks}. Назовите номер задачи.",
        en: "Several tasks fit: {tasks}. Say the task's number.",
        uk: "Підходять кілька завдань: {tasks}. Назвіть номер завдання.",
        sk: "Hodí sa viac úloh: {tasks}. Povedzte číslo úlohy.",
    }
    /// An answer to a task by its name that is neither a yes nor a no: not passed on.
    pub fn task_answer_unclear() {
        ru: "Задаче голосом передаю только «да» или «нет».",
        en: "Only a yes or a no goes to a task by voice.",
        uk: "Завданню голосом передаю лише «окей» або «ні».",
        sk: "Úlohe hlasom odovzdám len «áno» alebo «nie».",
    }
    /// A server's question that waited from before the talk began (turned on, another
    /// chat, the window restarted), read with a word that it still waits: not news.
    pub fn still_waits(question: &str) {
        ru: "Ещё ждёт вашего ответа: {question}",
        en: "Still waiting for your answer: {question}",
        uk: "Ще чекає на вашу відповідь: {question}",
        sk: "Stále čaká na vašu odpoveď: {question}",
    }
    /// What talk says when the words after a question it read aloud were neither a yes nor a no
    /// ([`crate::talk`]'s `consent`).
    pub fn answer_unclear() {
        ru: "Это не похоже на ответ: скажите «да» или «нет».",
        en: "That did not sound like an answer: say yes or no.",
        uk: "Це не схоже на відповідь: скажіть «окей» або «ні».",
        sk: "To neznelo ako odpoveď: povedzte «áno» alebo «nie».",
    }
    /// What talk says when the microphone is back.
    pub fn back() { ru: "Слушаю.", en: "Listening.", uk: "Слухаю.", sk: "Počúvam." }
    /// What talk says when the user paused the microphone.
    pub fn mic_off_said() { ru: "Не слушаю.", en: "Not listening.", uk: "Не слухаю.", sk: "Nepočúvam." }
    pub fn mic_off() {
        ru: "Микрофон выключился: включите «Разговор» снова",
        en: "The microphone went off: turn «Talk» on again",
        uk: "Мікрофон вимкнувся: увімкніть «Розмову» знову",
        sk: "Mikrofón sa vypol: zapnite «Rozhovor» znova",
    }
    /// Words the microphone heard that were said to someone else: the
    /// chat's quiet mark of them, never told to the agent (#1771).
    pub fn aside(text: &str) {
        ru: "Не вам: «{text}»",
        en: "Not to you: «{text}»",
        uk: "Не вам: «{text}»",
        sk: "Nie vám: «{text}»",
    }
    pub fn voice(why: &str) { ru: "Голос: {why}", en: "Voice: {why}", uk: "Голос: {why}", sk: "Hlas: {why}" }
    /// The conversation's microphone went (the network dropped): it is asked for again ([`crate::talk`]).
    pub fn mic_again(why: &str) {
        ru: "Микрофон: {why} — подключаю снова…",
        en: "Microphone: {why} — connecting again…",
        uk: "Мікрофон: {why} — підключаю знову…",
        sk: "Mikrofón: {why} — pripájam znova…",
    }
    /// A phrase not sent: the chat's folder went ([`crate::gone`]).
    pub fn folder_went() {
        ru: "Папки чата больше нет: выберите для него другую",
        en: "The chat's folder is gone: choose another for it",
        uk: "Теки чату більше немає: виберіть для нього іншу",
        sk: "Priečinok chatu už neexistuje: vyberte preň iný",
    }
    /// Talk was on when the window went, but whom it talked with is gone.
    pub fn not_resumed() {
        ru: "«Разговор» не продолжен: чата, о котором он шёл, больше нет",
        en: "«Talk» did not resume: the chat it was about is gone",
        uk: "«Розмову» не продовжено: чату, про який вона йшла, більше немає",
        sk: "«Rozhovor» nepokračuje: chat, o ktorom bol, už neexistuje",
    }
    pub fn voice_silent() { ru: "голос не ответил", en: "the voice did not answer", uk: "голос не відповів", sk: "hlas neodpovedal" }
}
