// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Удалить навсегда» says: its menu item, the card that asks first
//! and what it will erase, and the note after.

nova_words::phrases! {
    pub fn delete_forever() { ru: "Удалить навсегда…", en: "Delete forever…", uk: "Видалити назавжди…", sk: "Odstrániť navždy…" }
    pub fn delete() { ru: "Удалить навсегда", en: "Delete forever", uk: "Видалити назавжди", sk: "Odstrániť navždy" }
    pub fn cancel() { ru: "Отмена", en: "Cancel", uk: "Скасувати", sk: "Zrušiť" }
    pub fn ask(title: &str) {
        ru: "Удалить «{title}» навсегда?",
        en: "Delete «{title}» forever?",
        uk: "Видалити «{title}» назавжди?",
        sk: "Odstrániť «{title}» navždy?",
    }
    pub fn conversation() {
        ru: "Переписка, файлы чата и вывод команд",
        en: "The conversation, the chat's files and command output",
        uk: "Листування, файли чату й вивід команд",
        sk: "Konverzácia, súbory četu a výstup príkazov",
    }
    pub fn cli_session() {
        ru: "Сессия агента, начатая Помощником (из терминала или Claude Desktop — уйдёт в архив)",
        en: "The agent's session the assistant started (one from a terminal or Claude Desktop is archived)",
        uk: "Сесія агента, яку почав Помічник (з термінала чи Claude Desktop — піде в архів)",
        sk: "Relácia agenta, ktorú začal Pomocník (z terminálu či Claude Desktop sa archivuje)",
    }
    pub fn worktree(name: &str, branch: &str) {
        ru: "Рабочая папка {name} и ветка {branch} — если в них нет работы, которой нет на сервере или в основной ветке",
        en: "Worktree {name} and branch {branch} — unless they hold work found neither on the server nor in the main branch",
        uk: "Робоча тека {name} і гілка {branch} — якщо в них немає роботи, якої немає на сервері чи в основній гілці",
        sk: "Pracovný priečinok {name} a vetva {branch} — ak v nich nie je práca, ktorá nie je na serveri ani v hlavnej vetve",
    }
    pub fn open_first() {
        ru: "Чат сейчас открыт: сначала он закроется",
        en: "The chat is open: it closes first",
        uk: "Чат зараз відкритий: спершу він закриється",
        sk: "Čet je otvorený: najprv sa zavrie",
    }
    pub fn no_undo() { ru: "Вернуть будет нельзя.", en: "This cannot be undone.", uk: "Повернути буде не можна.", sk: "Nedá sa to vrátiť." }
    pub fn deleting(title: &str) { ru: "«{title}» удаляется…", en: "Deleting «{title}»…", uk: "«{title}» видаляється…", sk: "«{title}» sa odstraňuje…" }
    fn deleted_of(title: &str, freed: &str) {
        ru: "«{title}» удалён навсегда, освобождено {freed}.",
        en: "«{title}» is deleted forever, {freed} freed.",
        uk: "«{title}» видалено назавжди, звільнено {freed}.",
        sk: "«{title}» je navždy odstránený, uvoľnené {freed}.",
    }
    fn kept_of(what: &str, why: &str) {
        ru: "Оставлено: {what} — {why}.",
        en: "Kept: {what} — {why}.",
        uk: "Залишено: {what} — {why}.",
        sk: "Ponechané: {what} — {why}.",
    }
    pub fn not_deleted(title: &str, why: &str) {
        ru: "«{title}» не удалён: {why}",
        en: "«{title}» is not deleted: {why}",
        uk: "«{title}» не видалено: {why}",
        sk: "«{title}» nie je odstránený: {why}",
    }
}

/// After a deletion: «"X" удалён навсегда, освобождено 2 МБ.» and, for
/// each thing kept, what and why.
pub fn deleted(title: &str, freed: u64, kept: &[(String, String)]) -> String {
    let mut said = deleted_of(title, &nova_words::size(freed));
    for (what, why) in kept {
        said.push(' ');
        said.push_str(&kept_of(what, why));
    }
    said
}
