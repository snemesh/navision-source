// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the service says, in every language Помощник speaks
//! ([`nova_words::lang`]): errors and notes in a chat, «Охрана»'s warnings,
//! a dispatcher's news of its tasks. Each phrase is a function named for
//! what it says; the code that says it calls it.

pub mod autopilot;
pub mod board;
pub mod chat;
pub mod close;
pub mod decisions;
pub mod endings;
pub mod guard;
pub mod ledger;
pub mod reclaim;
pub mod relocate;
pub mod secretary;
pub mod tasks;
pub mod tree;
pub mod voice_down;

#[cfg(test)]
mod tests {
    use nova_words::lang::{with, Lang};

    /// What the service says follows the language chosen: a task's line,
    /// «Охрана»'s warning, a worktree's note and the dispatcher's own
    /// instructions, which name the marks it will read.
    #[test]
    fn the_service_speaks_the_language_chosen() {
        let said = |lang| {
            with(lang, || {
                let line = format!("{}: {}", super::tasks::task_titled(3, "tests"), super::tasks::plan(2, 5));
                (line, super::guard::in_file(super::guard::AWS_KEY.get()), super::tree::changed_files(3))
            })
        };
        assert_eq!(said(Lang::Ru), ("Задача 3 «tests»: план 2/5".into(), "Ключ AWS в файле".into(), "3 файла с изменениями".into()));
        assert_eq!(said(Lang::En), ("Task 3 «tests»: plan 2/5".into(), "AWS key in a file".into(), "3 files with changes".into()));
        assert_eq!(said(Lang::Uk), ("Задача 3 «tests»: план 2/5".into(), "Ключ AWS у файлі".into(), "3 файли зі змінами".into()));
        assert_eq!(said(Lang::Sk), ("Úloha 3 «tests»: plán 2/5".into(), "Kľúč AWS v súbore".into(), "3 súbory so zmenami".into()));
        let told = with(Lang::En, || crate::dispatcher::instructions("", true, false));
        assert!(told.contains("«[task updates]»") && told.contains("«Task round»") && told.contains("«Guard — …»") && told.contains("spoken English"), "{told}");
    }
}
