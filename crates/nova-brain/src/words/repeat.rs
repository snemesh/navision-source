// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the «Повторять» panel says: how often, in which hours, where the
//! result goes, and how each run went.

nova_words::phrases! {
    pub fn round_the_clock() { ru: "Круглые сутки", en: "Round the clock", uk: "Цілодобово", sk: "Nonstop celý deň" }
    pub fn no_repeat() { ru: "Не повторять", en: "Do not repeat", uk: "Не повторювати", sk: "Neopakovať" }
    pub fn when_told() { ru: "Только когда скажешь", en: "Only when you say", uk: "Тільки коли скажеш", sk: "Len keď poviete" }
    pub fn hourly() { ru: "Каждый час", en: "Every hour", uk: "Щогодини", sk: "Každú hodinu" }
    pub fn daily() { ru: "Каждый день", en: "Every day", uk: "Щодня", sk: "Každý deň" }
    pub fn at(time: &str) { ru: "В {time}", en: "At {time}", uk: "О {time}", sk: "O {time}" }
    pub fn on_weekdays() { ru: "По будням", en: "Weekdays", uk: "У будні", sk: "Cez pracovné dni" }
    pub fn weekdays_at(time: &str) { ru: "Пн–Пт в {time}", en: "Mon–Fri at {time}", uk: "Пн–Пт о {time}", sk: "Po–Pi o {time}" }
    pub fn nonstop() { ru: "Без остановки", en: "Nonstop", uk: "Без зупинки", sk: "Bez prestávky" }
    pub fn after_last() {
        ru: "Сразу после прошлого запуска",
        en: "Right after the last run",
        uk: "Одразу після минулого запуску",
        sk: "Hneď po minulom spustení",
    }
    pub fn weekly() { ru: "Раз в неделю", en: "Once a week", uk: "Раз на тиждень", sk: "Raz za týždeň" }
    pub fn by_event() { ru: "По событию GitHub", en: "On a GitHub event", uk: "За подією GitHub", sk: "Pri udalosti GitHubu" }
    pub fn by_event_sub() { ru: "CI, PR, issue", en: "CI, PR, issue", uk: "CI, PR, issue", sk: "CI, PR, issue" }
    pub fn mon() { ru: "Пн", en: "Mon", uk: "Пн", sk: "Po" }
    pub fn tue() { ru: "Вт", en: "Tue", uk: "Вт", sk: "Ut" }
    pub fn wed() { ru: "Ср", en: "Wed", uk: "Ср", sk: "St" }
    pub fn thu() { ru: "Чт", en: "Thu", uk: "Чт", sk: "Št" }
    pub fn fri() { ru: "Пт", en: "Fri", uk: "Пт", sk: "Pi" }
    pub fn sat() { ru: "Сб", en: "Sat", uk: "Сб", sk: "So" }
    pub fn sun() { ru: "Вс", en: "Sun", uk: "Нд", sk: "Ne" }
    pub fn every_few_hours() { ru: "Каждые несколько часов", en: "Every few hours", uk: "Кожні кілька годин", sk: "Každých pár hodín" }

    pub fn in_dialog() { ru: "Только в диалоге", en: "Only in the chat", uk: "Тільки в діалозі", sk: "Len v rozhovore" }
    pub fn append() { ru: "Дописывать в файл", en: "Append to a file", uk: "Дописувати у файл", sk: "Pripisovať do súboru" }
    pub fn new_file() { ru: "Новый файл в папке", en: "A new file in a folder", uk: "Новий файл у теці", sk: "Nový súbor v priečinku" }

    pub fn today(time: &str) { ru: "Сегодня {time}", en: "Today {time}", uk: "Сьогодні {time}", sk: "Dnes {time}" }
    pub fn yesterday(time: &str) { ru: "Вчера {time}", en: "Yesterday {time}", uk: "Учора {time}", sk: "Včera {time}" }
    pub fn skipped() {
        ru: "Пропущен: прошлый ещё шёл",
        en: "Skipped: the last one was still running",
        uk: "Пропущено: минулий ще йшов",
        sk: "Vynechané: minulé ešte bežalo",
    }
    pub fn running(lasted: &str) { ru: "Идёт {lasted}", en: "Running {lasted}", uk: "Іде {lasted}", sk: "Beží {lasted}" }
    pub fn seconds(s: i64) { ru: "{s} с", en: "{s} s", uk: "{s} с", sk: "{s} s" }
    pub fn minutes(m: i64) { ru: "{m} мин", en: "{m} min", uk: "{m} хв", sk: "{m} min" }
    pub fn hours(h: i64) { ru: "{h} ч", en: "{h} h", uk: "{h} год", sk: "{h} h" }
    pub fn hours_minutes(h: i64, m: i64) { ru: "{h} ч {m} мин", en: "{h} h {m} min", uk: "{h} год {m} хв", sk: "{h} h {m} min" }
    pub fn run(n: &str) { ru: "Запуск {n}", en: "Run {n}", uk: "Запуск {n}", sk: "Spustenie {n}" }
    /// The name of a task's result when the task has no title.
    pub fn task_file(id: u64) { ru: "задача-{id}", en: "task-{id}", uk: "задача-{id}", sk: "uloha-{id}" }
}
