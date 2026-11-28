// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a dispatcher hears of its ledger of work ([`nova_agent::ledger`]):
//! the marks on its tasks' lines — no goal written yet, the goal to judge
//! the result by — and the line of new work in its project.

nova_words::phrases! {
    /// New input is interpreted by the manager; the previous acceptance is retained.
    pub fn after_acceptance(goal: &str) {
        ru: "новое сообщение после приёмки цели «{goal}»: определи, нужна ли новая цель; прежнюю приёмку сохрани",
        en: "new input after accepting goal «{goal}»: decide whether it introduces a new goal; retain the previous acceptance",
        uk: "нове повідомлення після приймання цілі «{goal}»: визнач, чи потрібна нова ціль; попереднє приймання збережи",
        sk: "nová správa po prijatí cieľa «{goal}»: posúď, či potrebuje nový cieľ; predošlé prijatie zachovaj",
    }
    /// New work it looks after started (the user's own chat in the project): it has no entry yet.
    pub fn new_work(head: &str, first: &str) {
        ru: "{head}: новая работа в проекте, цели в журнале нет; первое сообщение: «{first}»",
        en: "{head}: new work in the project, no goal in your ledger; its first message: «{first}»",
        uk: "{head}: нова робота в проєкті, цілі в журналі немає; перше повідомлення: «{first}»",
        sk: "{head}: nová práca v projekte, v denníku nie je cieľ; prvá správa: «{first}»",
    }
    /// A line's mark: the work has no entry in the ledger.
    pub fn no_goal() { ru: "цели в журнале нет", en: "no goal in your ledger", uk: "цілі в журналі немає", sk: "v denníku nie je cieľ" }
    /// A line's mark at a turn's end: the goal to judge the result by.
    pub fn judge_by(goal: &str, done_when: &str) {
        ru: "цель по журналу: «{goal}», достигнута, когда: «{done_when}»",
        en: "goal in your ledger: «{goal}», reached when: «{done_when}»",
        uk: "ціль за журналом: «{goal}», досягнута, коли: «{done_when}»",
        sk: "cieľ podľa denníka: «{goal}», dosiahnutý, keď: «{done_when}»",
    }
    /// The same, with nothing written on what shows it reached.
    pub fn judge_by_goal(goal: &str) {
        ru: "цель по журналу: «{goal}»",
        en: "goal in your ledger: «{goal}»",
        uk: "ціль за журналом: «{goal}»",
        sk: "cieľ podľa denníka: «{goal}»",
    }
    /// A round's mark: the work rests, its goal is still open, nothing but the dispatcher moves it.
    pub fn rests_open() {
        ru: "стоит, цель не достигнута: кроме тебя, её никто не сдвинет",
        en: "it rests with its goal not reached: nobody but you moves it on",
        uk: "стоїть, ціль не досягнута: окрім тебе, її ніхто не зрушить",
        sk: "stojí, cieľ nie je dosiahnutý: nikto okrem teba ju neposunie",
    }
    /// A round's mark: its turn is over and the entry was not written since.
    pub fn to_judge() {
        ru: "ход окончен, итог по цели ещё не отмечен",
        en: "its turn is over, its result not judged against the goal yet",
        uk: "хід закінчено, підсумок за ціллю ще не відмічено",
        sk: "ťah skončil, výsledok podľa cieľa ešte nie je zaznačený",
    }
}
