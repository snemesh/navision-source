// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The words of the limit chip's menu: every window of the subscription's
//! limits, when they were read, and «Обновить».

nova_words::phrases! {
    pub fn caption(who: &str) { ru: "Лимиты · {who}", en: "Limits · {who}", uk: "Ліміти · {who}", sk: "Limity · {who}" }
    pub fn plan(plan: &str) { ru: "подписка {plan}", en: "{plan} plan", uk: "підписка {plan}", sk: "predplatné {plan}" }
    pub fn resets(when: &str) { ru: "Обнулится {when}", en: "Resets {when}", uk: "Обнулиться {when}", sk: "Vynuluje sa {when}" }
    pub fn started_over() { ru: "Окно обнулилось", en: "The window has started over", uk: "Вікно обнулилося", sk: "Okno sa vynulovalo" }
    pub fn none_known() {
        ru: "Лимиты ещё не известны",
        en: "The limits are not known yet",
        uk: "Ліміти ще не відомі",
        sk: "Limity zatiaľ nie sú známe",
    }
    pub fn refresh() { ru: "Обновить", en: "Refresh", uk: "Оновити", sk: "Obnoviť" }
    pub fn refreshing() { ru: "Обновляю…", en: "Refreshing…", uk: "Оновлюю…", sk: "Obnovujem…" }
    pub fn failed(why: &str) {
        ru: "Не удалось обновить: {why}",
        en: "Could not refresh: {why}",
        uk: "Не вдалося оновити: {why}",
        sk: "Nepodarilo sa obnoviť: {why}",
    }
    pub fn read_now() { ru: "Обновлено только что", en: "Refreshed just now", uk: "Оновлено щойно", sk: "Obnovené práve teraz" }
    pub fn read_minutes(n: i64) { ru: "Обновлено {n} мин назад", en: "Refreshed {n} min ago", uk: "Оновлено {n} хв тому", sk: "Obnovené pred {n} min" }
    pub fn read_hours(n: i64) { ru: "Обновлено {n} ч назад", en: "Refreshed {n} h ago", uk: "Оновлено {n} год тому", sk: "Obnovené pred {n} h" }
    pub fn read_on(when: &str) { ru: "Обновлено {when}", en: "Refreshed {when}", uk: "Оновлено {when}", sk: "Obnovené {when}" }
    pub fn heard(ago: &str) {
        ru: "{ago} · по словам чата",
        en: "{ago} · as a chat told",
        uk: "{ago} · зі слів чату",
        sk: "{ago} · podľa chatu",
    }
}

/// A window's name: «seven_day» → «Неделя», «seven_day:Fable» → «Неделя ·
/// Fable» ([`nova_agent::usage::window::name`]).
pub use nova_agent::usage::window::name as window;

/// When limits were read, `ms_ago` before now: «только что», «12 мин назад»,
/// «3 ч назад»; a day or more: `on`, the moment said by the clock.
pub fn read_ago(ms_ago: i64, on: impl FnOnce() -> String) -> String {
    match ms_ago / 60_000 {
        ..=0 => read_now().into(),
        m @ 1..=59 => read_minutes(m),
        m if m < 24 * 60 => read_hours(m / 60),
        _ => read_on(&on()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_read_is_said_from_now() {
        let on = || "9.11 в 15:00".to_string();
        assert_eq!(read_ago(20_000, on), "Обновлено только что");
        assert_eq!(read_ago(12 * 60_000, on), "Обновлено 12 мин назад");
        assert_eq!(read_ago(3 * 3_600_000 + 5, on), "Обновлено 3 ч назад");
        assert_eq!(read_ago(30 * 3_600_000, on), "Обновлено 9.11 в 15:00");
    }
}
