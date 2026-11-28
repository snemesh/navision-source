// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the «Освободить место» page says.

use crate::reclaim::Kind;
use nova_words::lang::Forms;

const ITEMS: Forms = Forms { ru: ["штука", "штуки", "штук"], en: ["item", "items"], uk: ["штука", "штуки", "штук"], sk: ["položka", "položky", "položiek"] };

/// What a kind of leftover is called on the page.
pub fn kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Worktree => worktrees(),
        Kind::Branch => branches(),
        Kind::Target => targets(),
        Kind::Sandbox => sandboxes(),
        Kind::Other => others(),
    }
}

/// «3 штуки».
pub fn items(n: usize) -> String {
    ITEMS.count(n)
}

/// After a removal: «Удалено 3 штуки, освобождено 2,4 ГБ», and what was not.
pub fn removed(n: usize, freed: u64, failed: &[(String, String)]) -> String {
    let done = removed_of(&ITEMS.count(n), &nova_words::size(freed));
    match failed.first() {
        Some((_, why)) => format!("{done}. {}", not_removed(&ITEMS.count(failed.len()), why)),
        None => done,
    }
}

nova_words::phrases! {
    fn removed_of(items: &str, freed: &str) {
        ru: "Удалено {items}, освобождено {freed}",
        en: "Removed {items}, freed {freed}",
        uk: "Видалено {items}, звільнено {freed}",
        sk: "Odstránené {items}, uvoľnené {freed}",
    }
    fn not_removed(items: &str, why: &str) {
        ru: "Не удалено {items}: {why}",
        en: "Not removed {items}: {why}",
        uk: "Не видалено {items}: {why}",
        sk: "Neodstránené {items}: {why}",
    }
    pub fn title() { ru: "Освободить место", en: "Free up space", uk: "Звільнити місце", sk: "Uvoľniť miesto" }
    pub fn about() {
        ru: "Что оставили чаты и задачи Помощника: рабочие деревья закрытых задач, ветки, чьи коммиты уже на сервере или в основной ветке, \
             сборки target/ и остановленные копии NovaOS. Правки, незапушенные коммиты, открытые чаты, основная папка проекта и установленная \
             NovaOS не трогаются.",
        en: "What the assistant's chats and tasks left: worktrees of closed tasks, branches whose commits are on the server or in the main branch, \
             target/ builds and stopped NovaOS copies. Changes, unpushed commits, open chats, the project's main folder and the installed NovaOS \
             are never touched.",
        uk: "Що залишили чати й задачі Помічника: робочі дерева закритих задач, гілки, чиї коміти вже на сервері або в основній гілці, \
             збірки target/ і зупинені копії NovaOS. Правки, незапушені коміти, відкриті чати, основна папка проєкту й установлена NovaOS \
             не чіпаються.",
        sk: "Čo nechali chaty a úlohy asistenta: pracovné stromy uzavretých úloh, vetvy, ktorých commity sú na serveri alebo v hlavnej vetve, \
             zostavy target/ a zastavené kópie NovaOS. Zmeny, neodoslané commity, otvorené chaty, hlavný priečinok projektu a nainštalovaná \
             NovaOS sa nedotýkajú.",
    }
    pub fn worktrees() {
        ru: "Рабочие деревья закрытых задач",
        en: "Worktrees of closed tasks",
        uk: "Робочі дерева закритих задач",
        sk: "Pracovné stromy uzavretých úloh",
    }
    pub fn branches() { ru: "Ветки задач", en: "Task branches", uk: "Гілки задач", sk: "Vetvy úloh" }
    pub fn targets() { ru: "Сборки target/", en: "target/ builds", uk: "Збірки target/", sk: "Zostavy target/" }
    pub fn sandboxes() { ru: "Остановленные копии NovaOS", en: "Stopped NovaOS copies", uk: "Зупинені копії NovaOS", sk: "Zastavené kópie NovaOS" }
    pub fn others() { ru: "Другое", en: "Other", uk: "Інше", sk: "Iné" }
    pub fn looking() { ru: "Смотрю, что можно убрать…", en: "Looking for what can go…", uk: "Дивлюся, що можна прибрати…", sk: "Hľadám, čo sa dá odstrániť…" }
    pub fn removing() { ru: "Удаляю…", en: "Removing…", uk: "Видаляю…", sk: "Odstraňujem…" }
    pub fn nothing() { ru: "Убирать нечего.", en: "Nothing to clear.", uk: "Прибирати нічого.", sk: "Nie je čo odstrániť." }
    pub fn look_again() { ru: "Проверить снова", en: "Look again", uk: "Перевірити знову", sk: "Skontrolovať znova" }
    pub fn remove(size: &str) {
        ru: "Удалить выбранное · {size}",
        en: "Remove selected · {size}",
        uk: "Видалити вибране · {size}",
        sk: "Odstrániť vybrané · {size}",
    }
    pub fn sure(size: &str) { ru: "Точно удалить? · {size}", en: "Remove for sure? · {size}", uk: "Точно видалити? · {size}", sk: "Naozaj odstrániť? · {size}" }
    pub fn stays() { ru: "Остаётся", en: "Stays", uk: "Залишається", sk: "Zostáva" }
    pub fn no_service(err: &str) {
        ru: "Служба Помощника не ответила: {err}",
        en: "The assistant's service did not answer: {err}",
        uk: "Служба Помічника не відповіла: {err}",
        sk: "Služba asistenta neodpovedala: {err}",
    }
}

#[cfg(test)]
mod tests {
    use nova_words::lang::{with, Lang};

    #[test]
    fn a_removal_says_what_it_freed_and_what_it_did_not() {
        let failed = [("worktree:/r".to_string(), "1 файл с изменениями".to_string())];
        assert_eq!(with(Lang::Ru, || super::removed(3, 2_400_000_000, &failed)), "Удалено 3 штуки, освобождено 2,40 ГБ. Не удалено 1 штука: 1 файл с изменениями");
        assert_eq!(with(Lang::En, || super::removed(1, 0, &[])), "Removed 1 item, freed 0 Б");
    }
}
