// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What putting the CLIs' sessions away says ([`crate::shelf`]): a row's
//! «Убрать в архив», a group's «Скрыть неактивные сессии».

use nova_words::lang::Forms;

const SESSIONS: Forms =
    Forms { ru: ["сессия", "сессии", "сессий"], en: ["session", "sessions"], uk: ["сесія", "сесії", "сесій"], sk: ["relácia", "relácie", "relácií"] };

/// «3 сессии».
pub fn sessions(n: usize) -> String {
    format!("{n} {}", SESSIONS.of(n))
}

nova_words::phrases! {
    /// A session row's menu item.
    pub fn put_away() { ru: "Убрать в архив", en: "Archive", uk: "Прибрати в архів", sk: "Archivovať" }
    /// A put-away session row's menu item.
    pub fn bring_back() { ru: "Вернуть из архива", en: "Unarchive", uk: "Повернути з архіву", sk: "Vrátiť z archívu" }
    /// A session row's menu item: continue it here.
    pub fn resume() { ru: "Продолжить в чате", en: "Continue in a chat", uk: "Продовжити в чаті", sk: "Pokračovať v chate" }
    /// The «⋯» of a session row.
    pub fn row_menu() { ru: "Меню сессии", en: "Session menu", uk: "Меню сесії", sk: "Ponuka relácie" }
    /// A group's menu item.
    pub fn menu_sweep() { ru: "Скрыть неактивные сессии", en: "Hide inactive sessions", uk: "Сховати неактивні сесії", sk: "Skryť neaktívne relácie" }
    /// A group's menu item: the put-away sessions shown in its «История».
    pub fn show_hidden(n: usize) { ru: "Показать скрытые · {n}", en: "Show archived · {n}", uk: "Показати приховані · {n}", sk: "Zobraziť skryté · {n}" }
    /// A group's menu item while they are shown.
    pub fn hide_hidden() { ru: "Не показывать скрытые", en: "Hide archived", uk: "Не показувати приховані", sk: "Nezobrazovať skryté" }
    /// After it put them away.
    pub fn put_away_done(count: &str) {
        ru: "Скрыто в «Историю» проекта: {count}",
        en: "Moved to the project's «History»: {count}",
        uk: "Сховано в «Історію» проєкту: {count}",
        sk: "Presunuté do «Histórie» projektu: {count}",
    }
    /// The note's button that brings back what it says was put away.
    pub fn undo() { ru: "Вернуть", en: "Undo", uk: "Повернути", sk: "Vrátiť" }
    /// After «Вернуть».
    pub fn back_n(count: &str) {
        ru: "Возвращено из архива: {count}",
        en: "Back from the archive: {count}",
        uk: "Повернуто з архіву: {count}",
        sk: "Vrátené z archívu: {count}",
    }
    /// One session went away (the note over the composer).
    pub fn one_put_away(title: &str) {
        ru: "«{title}» — в архиве. Вернуть: поиск по списку или «Показать скрытые» в меню группы, затем «Вернуть из архива» в меню строки.",
        en: "«{title}» is archived. To bring it back: search the list or «Show archived» in the group's menu, then «Unarchive» in the row's menu.",
        uk: "«{title}» — в архіві. Повернути: пошук у списку або «Показати приховані» в меню групи, потім «Повернути з архіву» в меню рядка.",
        sk: "«{title}» je v archíve. Vrátiť: hľadanie v zozname alebo «Zobraziť skryté» v ponuke skupiny, potom «Vrátiť z archívu» v ponuke riadku.",
    }
    /// One came back.
    pub fn one_back(title: &str) {
        ru: "«{title}» возвращена из архива",
        en: "«{title}» is back from the archive",
        uk: "«{title}» повернуто з архіву",
        sk: "«{title}» je späť z archívu",
    }
    /// Claude Desktop's own archive could not be set: the Помощник hides it all the same.
    pub fn app_not_told(err: &str) {
        ru: "Скрыто в Помощнике, но Claude Desktop не узнал об архиве: {err}",
        en: "Hidden in the assistant, but Claude Desktop was not told: {err}",
        uk: "Приховано в Помічнику, але Claude Desktop не дізнався про архів: {err}",
        sk: "Skryté v Pomocníkovi, ale Claude Desktop sa o archíve nedozvedel: {err}",
    }
}
