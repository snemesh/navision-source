// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the window draws and names, in every language Помощник speaks
//! ([`nova_words::lang`]): a module per part of the window, a function per
//! phrase. What the model of the window says is `nova_brain::words`.

pub mod access;
pub mod steps;
pub mod repeat;
pub mod pages;
pub mod forge;
pub mod kit;
pub mod cards;
pub mod talk;
pub mod ui;
pub mod folder;
pub mod side;
pub mod queue;
pub mod react;
pub mod waits;
pub mod transcript;

#[cfg(test)]
mod tests {
    use nova_words::lang::{with, Lang};

    /// The window follows the language chosen: a run of steps summed up,
    /// the approval card's question, a check's summary word and talk's
    /// state, each in its own language.
    #[test]
    fn the_window_speaks_the_language_chosen() {
        let said = |lang| {
            with(lang, || {
                let steps = super::steps::KINDS[0].count(3);
                (steps, super::cards::allow_agent(), super::forge::PASSED.count(2), super::talk::listening())
            })
        };
        assert_eq!(said(Lang::Ru), ("3 команды".into(), "Разрешить агенту?", "2 прошли".into(), "Слушаю"));
        assert_eq!(said(Lang::En), ("3 commands".into(), "Allow the agent?", "2 passed".into(), "Listening"));
        assert_eq!(said(Lang::Uk), ("3 команди".into(), "Дозволити агентові?", "2 пройшли".into(), "Слухаю"));
        assert_eq!(said(Lang::Sk), ("3 príkazy".into(), "Povoliť agentovi?", "2 prešli".into(), "Počúvam"));
    }
}
