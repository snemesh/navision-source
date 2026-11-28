// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the card before archiving work says ([`crate::archive_work`]).

nova_words::phrases! {
    pub fn ask_under(tasks: &str) {
        ru: "Под ним работают {tasks}. Убрать в архив вместе с ними?",
        en: "{tasks} under it are at work. Archive them with it?",
        uk: "Під ним працюють {tasks}. Прибрати в архів разом з ними?",
        sk: "Pod ním pracujú {tasks}. Presunúť ich do archívu spolu s ním?",
    }
    pub fn ask_working(title: &str) {
        ru: "«{title}» сейчас работает. Убрать в архив?",
        en: "«{title}» is at work. Archive it?",
        uk: "«{title}» зараз працює. Прибрати в архів?",
        sk: "«{title}» práve pracuje. Presunúť do archívu?",
    }
    pub fn going_alone(title: &str) {
        ru: "В архив уйдёт «{title}»",
        en: "«{title}» goes to the archive",
        uk: "В архів піде «{title}»",
        sk: "Do archívu pôjde «{title}»",
    }
    pub fn going_with(title: &str, tasks: &str) {
        ru: "В архив уйдёт «{title}» и всё под ним: {tasks}",
        en: "«{title}» goes to the archive with everything under it: {tasks}",
        uk: "В архів піде «{title}» і все під ним: {tasks}",
        sk: "Do archívu pôjde «{title}» a všetko pod ním: {tasks}",
    }
    pub fn works(who: &str) {
        ru: "{who} работает: ход прервётся",
        en: "{who} is at work: its turn stops",
        uk: "{who} працює: хід перерветься",
        sk: "{who} pracuje: jeho ťah sa preruší",
    }
    pub fn waits(who: &str) {
        ru: "{who} ждёт вашего ответа",
        en: "{who} waits for your answer",
        uk: "{who} чекає на вашу відповідь",
        sk: "{who} čaká na vašu odpoveď",
    }
    pub fn repeats(who: &str) {
        ru: "{who} повторяется: повторы остановятся",
        en: "{who} repeats: its runs stop",
        uk: "{who} повторюється: повтори зупиняться",
        sk: "{who} sa opakuje: opakovania sa zastavia",
    }
    pub fn resumes(who: &str) {
        ru: "{who} продолжит после лимита: не продолжит",
        en: "{who} goes on after the limit: it will not",
        uk: "{who} продовжить після ліміту: не продовжить",
        sk: "{who} pokračuje po limite: nebude",
    }
    pub fn and_more(n: usize) { ru: "и ещё {n}", en: "and {n} more", uk: "і ще {n}", sk: "a ešte {n}" }
    pub fn archive() { ru: "В архив", en: "Archive", uk: "В архів", sk: "Do archívu" }
    pub fn keep() { ru: "Оставить", en: "Keep", uk: "Залишити", sk: "Ponechať" }
}
