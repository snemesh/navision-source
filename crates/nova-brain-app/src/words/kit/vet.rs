// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the card of an install being checked says.

nova_words::phrases! {
    pub fn install() { ru: "Установить", en: "Install", uk: "Встановити", sk: "Inštalovať" }
    pub fn cancel() { ru: "Отмена", en: "Cancel", uk: "Скасувати", sk: "Zrušiť" }
    pub fn checking() { ru: "Проверяю, что внутри…", en: "Checking what is inside…", uk: "Перевіряю, що всередині…", sk: "Kontrolujem, čo je vnútri…" }
    pub fn safe() { ru: "Безопасно", en: "Safe", uk: "Безпечно", sk: "Bezpečné" }
    pub fn questions() { ru: "Есть вопросы", en: "Has questions", uk: "Є питання", sk: "Sú otázky" }
    pub fn danger() { ru: "Опасно", en: "Dangerous", uk: "Небезпечно", sk: "Nebezpečné" }
    pub fn type_name(name: &str) {
        ru: "Введите «{name}», чтобы поставить всё равно",
        en: "Type «{name}» to install anyway",
        uk: "Введіть «{name}», щоб встановити все одно",
        sk: "Napíšte «{name}» a nainštaluje sa aj tak",
    }
    pub fn reading() { ru: "Модель читает пакет…", en: "A model is reading the package…", uk: "Модель читає пакет…", sk: "Model číta balík…" }
    pub fn skip_model() { ru: "Не ждать модели", en: "Don't wait for the model", uk: "Не чекати моделі", sk: "Nečakať na model" }
    pub fn from(origin: &str) { ru: "Откуда: {origin}", en: "From: {origin}", uk: "Звідки: {origin}", sk: "Odkiaľ: {origin}" }
    pub fn nothing() {
        ru: "Проверка ничего не нашла.",
        en: "The check found nothing.",
        uk: "Перевірка нічого не знайшла.",
        sk: "Kontrola nič nenašla.",
    }
    pub fn ask_questions() {
        ru: "Посмотрите находки: установить можно, если они вас устраивают.",
        en: "Look through the findings: install if they are fine with you.",
        uk: "Перегляньте знахідки: встановити можна, якщо вони вас влаштовують.",
        sk: "Prezrite si nálezy: nainštalujte, ak vám vyhovujú.",
    }
    pub fn warn_danger() {
        ru: "Пакет может навредить машине, украсть данные или настроить агента против вас.",
        en: "The package can harm the machine, steal data or turn the agent against you.",
        uk: "Пакет може зашкодити машині, вкрасти дані або налаштувати агента проти вас.",
        sk: "Balík môže poškodiť počítač, ukradnúť dáta alebo obrátiť agenta proti vám.",
    }
    pub fn whole() { ru: "весь пакет", en: "the whole package", uk: "весь пакет", sk: "celý balík" }
    pub fn more(n: usize) { ru: "И ещё находок: {n}", en: "{n} more findings", uk: "І ще знахідок: {n}", sk: "Ďalšie nálezy: {n}" }
    pub fn skipped(checker: &str, why: &str) {
        ru: "Не проверял {checker}: {why}",
        en: "Not checked by {checker}: {why}",
        uk: "Не перевіряв {checker}: {why}",
        sk: "Nekontroloval {checker}: {why}",
    }
    pub fn open_at(at: &str) { ru: "Открыть {at}", en: "Open {at}", uk: "Відкрити {at}", sk: "Otvoriť {at}" }
}
