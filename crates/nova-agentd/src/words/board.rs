// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the service says of a project's board by itself ([`nova_agent::board`]): a note told to the project's
//! dispatcher and to the work it is written for, the user's change of the plan, and a planned work that may start.

nova_words::phrases! {
    /// How every line of the board starts: the instructions name it ([`crate::board_words`]).
    pub fn head() { ru: "Доска проекта", en: "The project's board", uk: "Дошка проєкту", sk: "Tabuľa projektu" }
    /// A note on the board: `who` wrote it, `what` it is («договорённость #7 для w3»), its `text` quoted or hidden.
    pub fn noted(who: &str, what: &str, text: &str) {
        ru: "Доска проекта: {who} — {what}: {text}",
        en: "The project's board: {who} — {what}: {text}",
        uk: "Дошка проєкту: {who} — {what}: {text}",
        sk: "Tabuľa projektu: {who} — {what}: {text}",
    }
    /// The user changed the plan on the board in the window: `what` they changed, parts joined by «; ».
    pub fn user_planned(what: &str) {
        ru: "Доска проекта: человек поправил план — {what}. План теперь такой: держись его",
        en: "The project's board: the user changed the plan — {what}. This is the plan now: keep to it",
        uk: "Дошка проєкту: людина поправила план — {what}. План тепер такий: тримайся його",
        sk: "Tabuľa projektu: človek upravil plán — {what}. Toto je teraz plán: drž sa ho",
    }
    /// A part of [`user_planned`]: the project's goal, as written now.
    pub fn goal_set(goal: &str) {
        ru: "цель проекта: «{goal}»",
        en: "the project's goal: «{goal}»",
        uk: "мета проєкту: «{goal}»",
        sk: "cieľ projektu: «{goal}»",
    }
    /// A part of [`user_planned`]: a work added.
    pub fn work_added(work: &str) { ru: "новая работа {work}", en: "a new work {work}", uk: "нова робота {work}", sk: "nová práca {work}" }
    /// A part of [`user_planned`]: a work changed.
    pub fn work_changed(work: &str) { ru: "изменена работа {work}", en: "work {work} changed", uk: "змінено роботу {work}", sk: "zmenená práca {work}" }
    /// A part of [`user_planned`]: a work taken off the plan, and why.
    pub fn work_dropped(work: &str, why: &str) {
        ru: "снята работа {work}: {why}",
        en: "work {work} dropped: {why}",
        uk: "знято роботу {work}: {why}",
        sk: "zrušená práca {work}: {why}",
    }
    /// A planned work all of whose works before it are over now: reached, or dropped.
    pub fn ready(work: &str) {
        ru: "Доска проекта: работа {work} может начинаться — всё, после чего она идёт, достигнуто или снято",
        en: "The project's board: work {work} may start — all it comes after is reached or dropped",
        uk: "Дошка проєкту: роботу {work} можна починати — все, після чого вона йде, досягнуто або знято",
        sk: "Tabuľa projektu: prácu {work} možno začať — všetko, po čom nasleduje, je dosiahnuté alebo zrušené",
    }
    /// Session `task` went to the archive while its work's goal was open: the work is not dropped.
    pub fn unsettled(work: &str, task: u64) {
        ru: "Доска проекта: задача {task} ушла в архив, а цель работы {work} не достигнута. Реши: начать её снова новой задачей \
            (start_task с item) или снять (plan_set drop с причиной); работы после неё ждут этого решения",
        en: "The project's board: task {task} went to the archive while the goal of work {work} is not reached. Decide: start it \
            again with a new task (start_task with item) or drop it (plan_set drop with why); the works after it wait for that",
        uk: "Дошка проєкту: задача {task} пішла в архів, а мети роботи {work} не досягнуто. Виріши: почати її знову новою задачею \
            (start_task з item) або зняти (plan_set drop з причиною); роботи після неї чекають цього рішення",
        sk: "Tabuľa projektu: úloha {task} odišla do archívu, no cieľ práce {work} nie je dosiahnutý. Rozhodni: začať ju znova \
            novou úlohou (start_task s item) alebo ju zrušiť (plan_set drop s dôvodom); práce po nej na to čakajú",
    }
}
