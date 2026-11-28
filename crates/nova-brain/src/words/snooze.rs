// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Отложить» says: its choices, when a chat comes back, and what
//! the custom time's field takes.

use nova_words::lang::{current, Forms, Lang, Text};

const HOURS: Forms = Forms { ru: ["час", "часа", "часов"], en: ["hour", "hours"], uk: ["годину", "години", "годин"], sk: ["hodinu", "hodiny", "hodín"] };

/// «На 3 часа».
pub fn hours(n: usize) -> String {
    for_span(&format!("{n} {}", HOURS.of(n)))
}

const WEEKDAYS: [Text; 7] = [
    Text { ru: "пн", en: "Mon", uk: "пн", sk: "po" },
    Text { ru: "вт", en: "Tue", uk: "вт", sk: "ut" },
    Text { ru: "ср", en: "Wed", uk: "ср", sk: "st" },
    Text { ru: "чт", en: "Thu", uk: "чт", sk: "št" },
    Text { ru: "пт", en: "Fri", uk: "пт", sk: "pi" },
    Text { ru: "сб", en: "Sat", uk: "сб", sk: "so" },
    Text { ru: "вс", en: "Sun", uk: "нд", sk: "ne" },
];

/// «в пн в 9:00»: weekday `day` (0: Monday) at `time`.
pub fn weekday_at(day: usize, time: &str) -> String {
    on_day_at(WEEKDAYS[day % 7].get(), time)
}

/// The words for «tomorrow» the field takes, in the current language and
/// in Russian and English, which everyone types.
pub fn tomorrow_words() -> Vec<&'static str> {
    let mut words = vec!["завтра", "tomorrow", "zajtra"];
    if current() == Lang::Uk {
        words.push("завтра");
    }
    words
}

/// The words for «today» the field takes.
pub fn today_words() -> Vec<&'static str> {
    vec!["сегодня", "today", "dnes", "сьогодні"]
}

/// The word before a span the field skips («через 2 ч»).
pub fn through_word() -> &'static str {
    match current() {
        Lang::En => "in",
        Lang::Sk => "o",
        Lang::Uk => "через",
        Lang::Ru => "через",
    }
}

nova_words::phrases! {
    pub fn snooze() { ru: "Отложить", en: "Snooze", uk: "Відкласти", sk: "Odložiť" }
    pub fn snooze_custom() { ru: "Своё время…", en: "Custom time…", uk: "Свій час…", sk: "Vlastný čas…" }
    pub fn unsnooze() { ru: "Вернуть сейчас", en: "Bring back now", uk: "Повернути зараз", sk: "Vrátiť teraz" }
    /// A snoozed task's «Вернуть» on «Задачи», to a screen reader.
    pub fn unsnooze_task(title: &str) {
        ru: "Вернуть «{title}» сейчас",
        en: "Bring «{title}» back now",
        uk: "Повернути «{title}» зараз",
        sk: "Vrátiť «{title}» teraz",
    }
    pub fn for_span(span: &str) { ru: "На {span}", en: "For {span}", uk: "На {span}", sk: "Na {span}" }
    pub fn today_at(time: &str) { ru: "Сегодня в {time}", en: "Today at {time}", uk: "Сьогодні о {time}", sk: "Dnes o {time}" }
    pub fn tomorrow_at(time: &str) { ru: "Завтра в {time}", en: "Tomorrow at {time}", uk: "Завтра о {time}", sk: "Zajtra o {time}" }
    pub fn monday_at(time: &str) { ru: "В понедельник в {time}", en: "Monday at {time}", uk: "У понеділок о {time}", sk: "V pondelok o {time}" }
    pub fn on_day_at(day: &str, time: &str) { ru: "в {day} в {time}", en: "{day} at {time}", uk: "у {day} о {time}", sk: "v {day} o {time}" }
    pub fn date_at(date: &str, time: &str) { ru: "{date} в {time}", en: "{date} at {time}", uk: "{date} о {time}", sk: "{date} o {time}" }
    /// The line of a snoozed task on «Задачи».
    pub fn back_at(when: &str) { ru: "Вернётся {when}", en: "Back {when}", uk: "Повернеться {when}", sk: "Vráti sa {when}" }
    pub fn custom_title() { ru: "Отложить до…", en: "Snooze until…", uk: "Відкласти до…", sk: "Odložiť do…" }
    pub fn custom_hint() {
        ru: "14:30, завтра 10:00, 2 ч, 3 д",
        en: "14:30, tomorrow 10:00, 2 h, 3 d",
        uk: "14:30, завтра 10:00, 2 год, 3 д",
        sk: "14:30, zajtra 10:00, 2 h, 3 d",
    }
    pub fn custom_none() { ru: "Время не понятно", en: "No time in that", uk: "Час не зрозумілий", sk: "Čas nie je jasný" }
    pub fn custom_past() { ru: "Это время уже прошло", en: "That time has gone by", uk: "Цей час уже минув", sk: "Ten čas už uplynul" }
}
