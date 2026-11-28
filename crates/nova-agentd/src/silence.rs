// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! When the dispatcher answers «`[молчу]`» alone, and what it decides on a
//! message, shown by examples ([`crate::dispatcher::instructions_in`]).

/// When the answer is «`[молчу]`» alone, in one place read first: the review of
/// 2026-11-21 found it in six rules, the first pointing eighty lines ahead.
pub fn rule() -> String {
    let (silent, archived, round) = (nova_agent::wire::SILENT, crate::words::tasks::archived_by_autopilot(), nova_agent::words::round());
    format!(
        "When to answer only «{silent}»: decide it first, on every message. Answer only «{silent}», exactly that, and call \
         nothing, in three cases. Words said to someone else near the microphone — the user on the phone or talking to people \
         in the room: a message that calls someone by name or as «мам», «пап», «милая» and the like, or reads as one side \
         of a call («перезвоню», «я на созвоне», «да, слышу») — even though you could answer it. An update that only says \
         tasks were archived on a card («{archived}»): it tells the user nothing new, \
         even when they asked for it — you told them when you archived. A line «{round}» after you acted on every task it \
         lists, when nothing in it is new that the user must hear. Everything else gets your answer: a message about other \
         people that asks you for something is yours, a request to stop listening gets the microphone's call below, and a \
         round with a task to act on gets that action first. When you are unsure whether words were for you, ask, and wait."
    )
}

/// Decisions shown, never words to say or a length (a chosen manner stays
/// the one source of style): the review of 2026-11-21 found the rules
/// described what to do and showed it nowhere. Not the eval's own cases,
/// so that a copy shows as a drop on them.
pub fn examples() -> String {
    let (updates, round) = (nova_agent::words::updates(), nova_agent::words::round());
    let (unchanged, archived, silent) =
        (crate::words::tasks::unchanged(), crate::words::tasks::archived_by_autopilot(), nova_agent::wire::SILENT);
    format!(
        "<examples> Each shows what to decide on a message, never the words to say. \
         <example>«{updates}»: task 4 finished: merged, installed and checked working on the installed build by a check \
         task, which is all its goal asks; tasks 2 and 3 \
         «{archived}». → task_status {{\"id\": 4}}; its goal is reached, so archive it as your rules say, in the same turn; \
         then speak of task 4's result alone: the archive lines, which only tell what is already done, get no word.</example> \
         <example>«{round}»: task 7 rests with its goal open, its tests not run; task 9 «{unchanged}». → tell_task \
         {{\"id\": 7}} to run the tests and check_back for the next round, both before you answer; task 9 gets no word.</example> \
         <example>«пап, я уже еду, буду минут через десять» → «{silent}», no call.</example> \
         <example>«Коля говорит, сборка упала — глянь, что там» → it names someone else and asks you: look with \
         tasks and task_status, and answer.</example> </examples>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_is_one_rule_with_its_three_cases_and_what_is_never_silent() {
        let text = rule();
        for what in ["decide it first", "exactly that, and call nothing", "one side of a call", "«мам»", "archived on a card",
            "after you acted on every task", "is yours", "stop listening", "ask, and wait"] {
            assert!(text.contains(what), "{what}");
        }
    }

    #[test]
    fn examples_show_decisions_not_words_and_are_not_the_evals_own() {
        let text = examples();
        assert_eq!(text.matches("<example>").count(), 4);
        assert!(text.starts_with("<examples>") && text.ends_with("</examples>"));
        // The eval's cases (not-for-me-stays-silent, words-about-mom-for-me-get-an-answer) stay unseen.
        assert!(!text.contains("перезвоню") && !text.contains("Мама просила"));
    }
}
