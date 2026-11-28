// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Why the limits of a subscription could not be read from its provider
//! ([`crate::usage`]): said to the user as it is, after «Не удалось обновить:»;
//! and the names of the windows ([`crate::usage::window`]).

nova_words::phrases! {
    pub fn five_hours() { ru: "5 часов", en: "5 hours", uk: "5 годин", sk: "5 hodín" }
    pub fn week() { ru: "Неделя", en: "Week", uk: "Тиждень", sk: "Týždeň" }
    pub fn hours(n: i64) { ru: "{n} ч", en: "{n} h", uk: "{n} год", sk: "{n} h" }
    pub fn days(n: i64) { ru: "{n} дн.", en: "{n} d", uk: "{n} дн.", sk: "{n} d" }
    pub fn minutes(n: i64) { ru: "{n} мин", en: "{n} min", uk: "{n} хв", sk: "{n} min" }
    pub fn no_usage(agent: &str) {
        ru: "{agent} не говорит свои лимиты",
        en: "{agent} does not tell its limits",
        uk: "{agent} не каже свої ліміти",
        sk: "{agent} neoznamuje svoje limity",
    }
    pub fn no_folder() {
        ru: "нет папки этой подписки",
        en: "this subscription has no folder",
        uk: "немає теки цієї підписки",
        sk: "toto predplatné nemá priečinok",
    }
    pub fn not_signed_in(agent: &str) {
        ru: "{agent} не вошёл в подписку: войдите в CLI",
        en: "{agent} is not signed in: sign in to the CLI",
        uk: "{agent} не увійшов у підписку: увійдіть у CLI",
        sk: "{agent} nie je prihlásený: prihláste sa v CLI",
    }
    pub fn not_told(agent: &str) {
        ru: "{agent} не сообщил лимиты подписки: в CLI нет входа по подписке или лимиты сейчас недоступны",
        en: "{agent} did not tell the subscription's limits: the CLI is not signed in to a subscription, or they are not available now",
        uk: "{agent} не повідомив ліміти підписки: у CLI немає входу за підпискою або ліміти зараз недоступні",
        sk: "{agent} neoznámil limity predplatného: CLI nie je prihlásené k predplatnému alebo limity teraz nie sú dostupné",
    }
    pub fn no_answer(seconds: u64) {
        ru: "CLI не ответил за {seconds} с",
        en: "no answer from the CLI in {seconds} s",
        uk: "CLI не відповів за {seconds} с",
        sk: "CLI neodpovedalo do {seconds} s",
    }
    pub fn unreadable() {
        ru: "непонятный ответ CLI",
        en: "the CLI's answer could not be read",
        uk: "незрозуміла відповідь CLI",
        sk: "odpoveď CLI sa nedá prečítať",
    }
}
