// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the window says, in every language Помощник speaks
//! ([`nova_words::lang`]). Each phrase is a function named for what it
//! says; the code that says it calls it. Words the window only reads —
//! a spoken «стоп», a filler word in a title — stay where they are read.

pub mod archive;
pub mod autopilot;
pub mod board;
pub mod chat;
pub mod cloud;
pub mod composer;
pub mod context;
pub mod erase;
pub mod forge;
pub mod forget;
pub mod forms;
pub mod kit;
pub mod limits;
pub mod preview;
pub mod reclaim;
pub mod repeat;
pub mod shelf;
pub mod snooze;
pub mod status;
pub mod talk;
pub mod tasks;
pub mod tidy;

#[cfg(test)]
mod tests {
    use nova_words::lang::{with, Lang};

    /// The window follows the language chosen: a task's line on the board,
    /// a day's group, a hint and a run of a repeat, whose mark it reads in
    /// any language.
    #[test]
    fn the_window_speaks_the_language_chosen() {
        let said = |lang| with(lang, || (super::tasks::plan_at(2, 5, "cargo test"), super::tasks::days()[2], super::composer::upgrade(23)));
        assert_eq!(said(Lang::Ru), ("План 2/5 · cargo test".into(), "Вчера", "Обнови систему: 23 пакета".into()));
        assert_eq!(said(Lang::En), ("Plan 2/5 · cargo test".into(), "Yesterday", "Update the system: 23 packages".into()));
        assert_eq!(said(Lang::Uk), ("План 2/5 · cargo test".into(), "Учора", "Онови систему: 23 пакети".into()));
        assert_eq!(said(Lang::Sk), ("Plán 2/5 · cargo test".into(), "Včera", "Aktualizuj systém: 23 balíkov".into()));
        let mark = with(Lang::Ru, || nova_agent::words::run_mark(7, "каждый час"));
        assert_eq!(with(Lang::En, || crate::repeat::run_mark(&mark)), Some("Run 7".into()), "a Russian mark read in English");
        let mark = with(Lang::Sk, || nova_agent::words::run_mark(3, "každú hodinu"));
        assert_eq!(with(Lang::Uk, || crate::repeat::run_mark(&mark)), Some("Запуск 3".into()));
    }
}
