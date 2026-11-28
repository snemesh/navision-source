// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the agents' side of Помощник says, in every language it speaks
//! ([`nova_words::lang`]). The marks a dispatcher's model reads its news
//! by are here, so the service that writes them and the tools that name
//! them say the same.

use nova_words::lang::Text;

nova_words::phrases! {
    /// How a message of a dispatcher's task updates starts: its model knows
    /// by it that the user did not say this.
    pub fn updates() { ru: "[обновления задач]", en: "[task updates]", uk: "[оновлення задач]", sk: "[novinky úloh]" }
    /// How a dispatcher's round over its tasks starts
    /// ([`crate::wire::Request::CheckBack`]): a line of its tasks' updates.
    pub fn round() { ru: "Обход задач", en: "Task round", uk: "Обхід задач", sk: "Obchôdzka úloh" }
    /// The page of Помощник that lists a dispatcher's tasks.
    pub fn tasks_page() { ru: "Задачи", en: "Tasks", uk: "Задачі", sk: "Úlohy" }
    /// A task's question to the user, as its pending approval says it.
    pub fn question(asked: &str) { ru: "Вопрос: {asked}", en: "Question: {asked}", uk: "Питання: {asked}", sk: "Otázka: {asked}" }
    /// A dispatcher's ask to archive tasks, as its card waits in a brief
    /// ([`crate::archive_ask`]).
    pub fn to_archive(tasks: &str) { ru: "В архив: {tasks}", en: "To the archive: {tasks}", uk: "В архів: {tasks}", sk: "Do archívu: {tasks}" }
    /// An MCP server's yes-or-no question to the user, on one line
    /// ([`crate::elicit`]).
    pub fn server_asks(server: &str, message: &str) {
        ru: "{server} спрашивает: {message}",
        en: "{server} asks: {message}",
        uk: "{server} питає: {message}",
        sk: "{server} sa pýta: {message}",
    }
    /// The question's choices, after it.
    pub fn choices(text: &str, options: &str) {
        ru: "{text} (варианты: {options})",
        en: "{text} (options: {options})",
        uk: "{text} (варіанти: {options})",
        sk: "{text} (možnosti: {options})",
    }
}

/// The word of a repeat's run in its mark, «[повтор · запуск 7 · …]», in
/// every language: a journal keeps the marks of the language they were
/// written in.
pub const RUN: Text = Text { ru: "запуск", en: "run", uk: "запуск", sk: "spustenie" };

/// The days of a weekly repeat, Monday first, as «По {day} в 09:30» says them.
const ON_DAYS: [Text; 7] = [
    Text { ru: "понедельникам", en: "Mondays", uk: "понеділках", sk: "pondelky" },
    Text { ru: "вторникам", en: "Tuesdays", uk: "вівторках", sk: "utorky" },
    Text { ru: "средам", en: "Wednesdays", uk: "середах", sk: "stredy" },
    Text { ru: "четвергам", en: "Thursdays", uk: "четвергах", sk: "štvrtky" },
    Text { ru: "пятницам", en: "Fridays", uk: "п'ятницях", sk: "piatky" },
    Text { ru: "субботам", en: "Saturdays", uk: "суботах", sk: "soboty" },
    Text { ru: "воскресеньям", en: "Sundays", uk: "неділях", sk: "nedele" },
];

/// «По понедельникам в 09:30»: `day` from Monday (0).
pub fn weekly(day: u8, at: &str) -> String {
    on_days(ON_DAYS[usize::from(day % 7)].get(), at)
}

nova_words::phrases! {
    pub fn every_hour() { ru: "Каждый час", en: "Every hour", uk: "Щогодини", sk: "Každú hodinu" }
    pub fn every_hours(n: u8) { ru: "Каждые {n} ч", en: "Every {n} h", uk: "Кожні {n} год", sk: "Každé {n} h" }
    pub fn every_day(at: &str) { ru: "Каждый день в {at}", en: "Every day at {at}", uk: "Щодня о {at}", sk: "Každý deň o {at}" }
    pub fn weekdays(at: &str) { ru: "По будням в {at}", en: "Weekdays at {at}", uk: "У будні о {at}", sk: "Cez pracovné dni o {at}" }
    fn on_days(days: &str, at: &str) { ru: "По {days} в {at}", en: "{days} at {at}", uk: "По {days} о {at}", sk: "V {days} o {at}" }
    pub fn nonstop() { ru: "Без остановки", en: "Nonstop", uk: "Без зупинки", sk: "Bez prestávky" }
    /// A schedule of a newer NovaOS (`Every::Unknown`).
    pub fn unknown_schedule() {
        ru: "Расписание новой версии NovaOS", en: "A schedule of a newer NovaOS", uk: "Розклад нової версії NovaOS", sk: "Plán novšej verzie NovaOS"
    }
    /// «с 9 до 23».
    pub fn hours(from: u8, to: u8) { ru: "с {from} до {to}", en: "from {from} to {to}", uk: "з {from} до {to}", sk: "od {from} do {to}" }
    /// The first line of a run's message: its mark.
    pub fn run_mark(n: usize, said: &str) {
        ru: "[повтор · запуск {n} · {said}]",
        en: "[repeat · run {n} · {said}]",
        uk: "[повтор · запуск {n} · {said}]",
        sk: "[opakovanie · spustenie {n} · {said}]",
    }
    pub fn append_to(path: &str) {
        ru: "\n\nИтог этого запуска допиши в конец файла {path} (с датой и временем в заголовке).",
        en: "\n\nAppend this run's result to the end of {path} (with the date and time in its heading).",
        uk: "\n\nПідсумок цього запуску допиши в кінець файлу {path} (з датою й часом у заголовку).",
        sk: "\n\nVýsledok tohto spustenia pripíš na koniec súboru {path} (s dátumom a časom v nadpise).",
    }
    pub fn new_file_in(dir: &str) {
        ru: "\n\nИтог этого запуска запиши новым файлом в папку {dir}, с датой и временем в имени.",
        en: "\n\nWrite this run's result as a new file in {dir}, with the date and time in its name.",
        uk: "\n\nПідсумок цього запуску запиши новим файлом у теку {dir}, з датою й часом у назві.",
        sk: "\n\nVýsledok tohto spustenia zapíš ako nový súbor do priečinka {dir}, s dátumom a časom v názve.",
    }
}
pub mod brief;
pub mod cards;
pub mod labels;
pub mod servers;
pub mod steps;
pub mod accounts;
pub mod agents;
pub mod board;
pub mod hunt;
pub mod events;
pub mod usage;

#[cfg(test)]
mod tests {
    use nova_words::lang::{self, Lang};

    #[test]
    fn a_bug_hunt_is_known_as_one_in_every_language() {
        for l in lang::ALL {
            lang::with(l, || assert!(crate::known::about_bugs(super::hunt::bugs()), "{}", l.code()));
        }
    }

    #[test]
    fn a_failed_check_is_named_in_the_language_chosen() {
        use crate::probe::{Fault, Probe, Step};
        let refused = Probe { steps: vec![Step::failed(Fault::Key, "x")], models: vec![], said: None };
        assert_eq!(lang::with(Lang::En, || refused.word()), "Key refused");
        assert_eq!(lang::with(Lang::Uk, || crate::effort::label("high")), "Високе");
    }
}
