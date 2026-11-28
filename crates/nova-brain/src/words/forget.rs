// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Удалить проект…» of a project's menu says: the card that asks
//! first — what goes, what stays, who works — and the note after.

use nova_words::lang::Forms;

const CHATS: Forms = Forms { ru: ["чат", "чата", "чатов"], en: ["chat", "chats"], uk: ["чат", "чати", "чатів"], sk: ["čet", "čety", "četov"] };

/// «3 чата».
pub fn chats(n: usize) -> String {
    format!("{n} {}", CHATS.of(n))
}

nova_words::phrases! {
    pub fn ask(name: &str) {
        ru: "Удалить проект «{name}»?",
        en: "Delete the project «{name}»?",
        uk: "Видалити проєкт «{name}»?",
        sk: "Odstrániť projekt «{name}»?",
    }
    pub fn goes() {
        ru: "Проект уйдёт из списка вместе с его ролями и инструкциями",
        en: "The project leaves the list with its roles and instructions",
        uk: "Проєкт зникне зі списку разом із його ролями та інструкціями",
        sk: "Projekt zmizne zo zoznamu spolu so svojimi rolami a pokynmi",
    }
    pub fn dispatcher_goes() {
        ru: "Его Диспетчер уйдёт в архив",
        en: "Its dispatcher goes to the archive",
        uk: "Його Диспетчер піде в архів",
        sk: "Jeho dispečer pôjde do archívu",
    }
    pub fn folder_stays(path: &str) {
        ru: "Папка остаётся на диске: {path}",
        en: "The folder stays on the disk: {path}",
        uk: "Тека лишається на диску: {path}",
        sk: "Priečinok zostáva na disku: {path}",
    }
    pub fn folders_stay(path: &str, more: usize) {
        ru: "Папки остаются на диске: {path} и ещё {more}",
        en: "The folders stay on the disk: {path} and {more} more",
        uk: "Теки лишаються на диску: {path} і ще {more}",
        sk: "Priečinky zostávajú na disku: {path} a ešte {more}",
    }
    pub fn chats_stay(chats: &str) {
        ru: "Чаты и задачи проекта остаются ({chats}) и дальше работают с ролями системы",
        en: "The project's chats and tasks stay ({chats}) and go on with the system's roles",
        uk: "Чати й задачі проєкту лишаються ({chats}) і далі працюють із ролями системи",
        sk: "Čety a úlohy projektu zostávajú ({chats}) a ďalej pracujú s rolami systému",
    }
    pub fn at_work() {
        ru: "Сейчас в проекте идёт работа.",
        en: "Work is going on in the project now.",
        uk: "Зараз у проєкті триває робота.",
        sk: "V projekte práve prebieha práca.",
    }
    pub fn dispatcher_works() {
        ru: "Диспетчер работает: его ход прервётся",
        en: "The dispatcher is at work: its turn stops",
        uk: "Диспетчер працює: його хід перерветься",
        sk: "Dispečer pracuje: jeho ťah sa preruší",
    }
    pub fn works(who: &str) {
        ru: "{who} работает и не прервётся",
        en: "{who} is at work and goes on",
        uk: "{who} працює й не перерветься",
        sk: "{who} pracuje a pokračuje",
    }
    pub fn deleting(name: &str) {
        ru: "Проект «{name}» удаляется…",
        en: "Deleting the project «{name}»…",
        uk: "Проєкт «{name}» видаляється…",
        sk: "Projekt «{name}» sa odstraňuje…",
    }
    pub fn deleted(name: &str) {
        ru: "Проект «{name}» удалён. Папки и чаты остались.",
        en: "The project «{name}» is deleted. Its folders and chats stay.",
        uk: "Проєкт «{name}» видалено. Теки й чати лишилися.",
        sk: "Projekt «{name}» je odstránený. Priečinky a čety zostali.",
    }
    pub fn delete() { ru: "Удалить", en: "Delete", uk: "Видалити", sk: "Odstrániť" }
    pub fn cancel() { ru: "Отмена", en: "Cancel", uk: "Скасувати", sk: "Zrušiť" }
}
