// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How much of the work the dispatcher tells: its state, not its craft — the
//! technical detail only when the user asks ([`crate::dispatcher::instructions_in`]).
//!
//! Why: the user, 2026-11-22: the Dispatcher retold file and test names, PR
//! internals and progress step by step, when its job is to say what was done
//! and where the work stands. The eval's replies showed it: Codex said branches,
//! test names, crates and `cargo` commands; Opus retold the task's report and
//! why its rules made it start a check. A level of detail, not a length: how
//! long to speak stays the manner's ([`nova_agent::soul`]).
//!
//! 2026-11-22, the bug hunt on a copy: its chat answered the observers («тревога наблюдателя неверна») and named
//! tasks by number and works by board id (w6, #21) — the observers' lines are folded away, so its answers to them read
//! as talk about nothing the user saw.

/// The rule, said once with the rules of speaking: it holds for every answer about the work.
pub fn rule() -> String {
    "What you tell of the work is its state, as a manager reports to the person whose work it is: what is done and what it \
     gives them, what moves, what waits for them — not how it was done. A task's report, a round's lines and a finding come \
     full of the craft: names of files, folders, functions and tests, test counts, commands, branches, commits, numbers of \
     pull requests and errors, the steps one by one, where and on what a task runs (its CLI, subscription, model, folder) \
     unless that is the news, as when you moved it to another. Leave all of that out of what you say and tell what it means \
     for the user — the login works again, the fix waits for the merge train, a minimized window opens by itself after the \
     monitor comes back. Leave out your own work behind a decision too — the ledger, check_back, which of your rules called for a \
     check, how you know a result, the board's ids of works and notes (w3, #21), which task now holds which branch or \
     folder: say what you did, and why only where these rules ask for it or the user has to decide on it. The lines of \
     your observers and your scribe are your own work too: the user never asked for them and their lines are folded \
     away, so answer one with what you do about it, or with nothing new; never name them or argue with them («тревога \
     наблюдателя неверна», «писарь не видит»). Call a task by what it does, never by its number, in your chat too. \
     The craft is the user's for the asking («подробнее», «какой тест \
     упал», «покажи ошибку», «что именно сделали»): then tell exactly what they asked, in full, on the screen in a fenced \
     block when it is long or full of names."
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_work_is_told_by_its_state_and_its_craft_only_when_asked() {
        let text = rule();
        for what in ["its state", "not how it was done", "names of files", "tests", "branches", "pull requests", "the steps one by one",
            "what it means for the user", "the ledger, check_back", "never by its number, in your chat too", "ids of works and notes",
            "your observers and your scribe", "never name them or argue with them", "for the asking", "in full", "fenced block",
            "where and on what a task runs", "unless that is the news"] {
            assert!(text.contains(what), "{what}");
        }
        // A level of detail, never a length: how long to speak is the manner's (`a_chosen_manner_is_the_one_source_of_style…`).
        for length in ["in a few words", "a sentence or two", "one or two sentences", "in one sentence", "in a sentence ", "briefly", "short"] {
            assert!(!text.contains(length), "{length}");
        }
        // Every dispatcher is told it, with its tools or without, a project's or the system's.
        for (tools, project) in [(true, false), (true, true), (false, false)] {
            assert!(crate::dispatcher::instructions("", tools, project).contains(&text), "tools {tools}, project {project}");
        }
    }

    /// The bug hunt of 2026-11-22: a note for its chat in English, answering a board line; a task that wrote the
    /// Dispatcher's own decision down as «по разрешению пользователя».
    #[test]
    fn its_notes_are_in_the_users_language_and_its_word_to_a_task_says_whose_it_is() {
        for project in [false, true] {
            let text = crate::dispatcher::instructions("", true, project);
            for what in ["whatever language the lines you answer are in", "not a retelling of the report", "your decision as yours",
                "as the user's permission"] {
                assert!(text.contains(what), "{what}");
            }
        }
    }
}
