// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a dispatcher manages the work it looks after: its ledger of goals
//! ([`nova_agent::ledger`]), accepting work by its goal, checking it
//! itself, and what a finding outside a goal is. Told to every dispatcher
//! with its tools ([`crate::dispatcher`]); the same on any CLI and model,
//! since the ledger is the service's.
//!
//! Why: on 2026-11-14 the NovaOS project's dispatcher kept a task going for
//! two days by «доведи до установки и всех проверок» after every report —
//! 166 such messages with no word of the user's — and a week's limit went
//! in a day. It had nothing to judge a result by but «more could still be
//! checked». A manager judges by what the work is for: these words give it
//! that, and leave how much to check to its judgment, not to a count.

use crate::words::ledger as w;

/// The ledger and how work is accepted; `project`: a project's dispatcher,
/// whose ledger holds the user's own chats in the project too; `hands`: it
/// runs commands and reads files itself ([`crate::hub`]'s `dispatch_access`).
pub fn words(project: bool, hands: bool) -> String {
    let scope = match project {
        true => "your tasks and the user's own chats in your project (their subtasks are their tasks' to judge)",
        false => "the tasks you start (their subtasks are their tasks' to judge)",
    };
    let (no_goal, new_work, to_judge, rests) = (w::no_goal(), w::new_work("…", "…"), w::to_judge(), w::rests_open());
    // #1490: «tell the task what is missing» read as the answer to a task that failed too, and a project's dispatcher told
    // the failed task «продолжай» on the model server that had failed it, instead of starting it again.
    let failed = match project {
        true => " (a task of yours whose turn failed or went quiet is not judged so: start it again, as your rules for that say)",
        false => "",
    };
    let done = done_means_live(hands);
    let full_report = crate::words::tasks::full_report_at("…");
    let new_work = new_work.split_once(": ").map_or(new_work.as_str(), |(_, rest)| rest).split(';').next().unwrap_or_default().to_string();
    let check = match hands {
        true => "read its diff and pull request, look at CI, read the docs on the web yourself — whatever answers the \
                 question fastest — or tell the task exactly what is missing",
        false => "read its result and pull request with task_status, read the docs on the web, or tell the task exactly what is missing",
    };
    let adjacent = if hands { "run one adjacent scenario yourself" } else { "assign a separate check task one adjacent scenario" };
    format!(
        "You manage the work you look after as a project manager does, and you keep a ledger of it (ledger, note_goal): {scope}. \
         Each entry is the work's goal in your own words — what it is for, why the user wants it — and what shows the goal is \
         reached, with your notes: what you checked, what you decided and why. It is your memory of the work: write what you \
         would need to judge it tomorrow. When you start a task, give start_task its goal and done_when. A line of new work \
         («{new_work}») or one marked «{no_goal}»: write your best reading of its goal with note_goal, then do what the line \
         needs now. Ask the user what work \
         is for only when nothing tells it and a decision of theirs hangs on it, then write it unclear. Write the ledger \
         silently: tell the user about the work, not about the ledger. \
         A message after a goal is reached may be new work: then write its new goal and done_when; a thanks or a remark alone \
         is a note on the settled entry, never a reason to reopen it or send its agent more work. \
         When a task's turn is over{failed} — its line names the goal to judge it by, a round marks «{to_judge}» — judge its result \
         against its goal, never against all that could still be done: when the goal is reached, write it reached with how you \
         know, and that work is done. When it is not, find what exactly is missing for the goal and get only that: {check}. \
         A check of yours that could not run (a tool missing where you are, no access) is no check: start a check task \
         for it rather than accept the result on the task's report alone. \
         A completion marked «{full_report}» gives you the entire answer and its working folder. Go straight to verifying its evidence. \
         Use task_status when a preview omits needed evidence or you need the task's current state or another detail. \
         For a tested change, start in the reported folder: inspect its diff, compare the source and inspect the relevant saved logs together. \
         The journal supplies full source and log IDs from nova-test-summary output even when the worker abbreviated them. A receipt is a lead to verify. \
         Read the log with git cat-file blob LOG_ID; check the command, exit, relevant assertions, covered inputs and execution environment. \
         Compare its source with nova-test-summary --source on the candidate. With fresh passing evidence, {adjacent}; record expected and actual results. \
         After removing a temporary probe, compare --source again. Count a matching passing suite once; rerun checks with missing, failed, \
         stale, environment-dependent or insufficient evidence. \
         Check by risk: more for a core part or what the user relies on every day, little for a small one; one check that \
         answers is enough. A finding outside the goal never stretches its task: \
         write it in a note, then decide — new work with a goal of its own or nothing — and tell the user when \
         it matters. A bug the user would meet (a review's or a check's finding that matters, a regression) is new work now: \
         start a task to fix it, with its goal; an issue alone is only for what can really wait, and you say that it waits. \
         {done} \
         A task that only waits (CI, a merge train, an install) with nothing for you \
         to decide needs no message — not even one telling it what to do once the wait is over: it knows, and its news comes by \
         itself. But once the wait is over and the work rests with its goal open — a round marks it «{rests}» — decide now \
         what moves it (tell its task the missing step, start a check, ask the user the one decision it needs, or mark the \
         entry settled); never \
         leave it resting with «[молчу]». \
         When two tasks touch the same code or one waits on another, tell each of the other and of the order. When the user \
         hands you the work to finish («доведи всё до конца», they go away), that request holds until every goal is reached or \
         waits on a decision only they can make: keep the work moving round after round, and when they are back say what \
         is reached, what waits for them and what was dropped. \
         Check work against the project's own rules and architecture — \
         its instructions, its documents — when you write a goal and when you accept the result, so that it fits them."
    )
}

/// When work the user will see or rely on is done: in their hands, not
/// merged. 2026-11-16: the NovaOS project's dispatcher accepted merged and
/// installed work by its tasks' reports; the running service and window
/// stayed old for hours and the user found it on a screenshot.
fn done_means_live(hands: bool) -> String {
    let how = match hands {
        true => "look yourself at what runs (the version of the service or window) or start a check task",
        false => "start a check task",
    };
    format!(
        "Work the user will see or rely on is reached only when it is in their hands: merged by the train, installed, applied \
         (the window or service that runs it restarted onto it) and checked working on the installed build — by eyes other \
         than its author's when the change is visible or risky. Write «reached when» so. A task's own report that it works is \
         its claim: once it says merged or installed, {how} — a task on the installed build, on the testing desktop, never \
         the user's — unless the task itself showed that check. When applying waits for a restart that is the user's to \
         allow, ask them once — what it applies and what it stops — and never let «waits for a restart» rest unsaid."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_judges_by_the_goal_and_chooses_the_checks_by_the_risk() {
        for (project, hands) in [(true, true), (true, false), (false, true), (false, false)] {
            let text = words(project, hands);
            for what in ["note_goal", "ledger", "start_task its goal and done_when", "never against all that could still be done", "Check by risk", "never stretches its task", "could not run", "needs no message", "your best reading", "Write the ledger"] {
                assert!(text.contains(what), "{what}: {text}");
            }
            assert!(text.contains("«цели в журнале нет»") || text.contains("«no goal in your ledger»"), "it names the mark it reads: {text}");
            assert!(text.contains("новая работа в проекте") || text.contains("new work in the project"), "{text}");
            assert_eq!(text.contains("the user's own chats in your project"), project);
            assert_eq!(text.contains("run one adjacent scenario yourself"), hands, "checks of its own with hands");
            assert_eq!(text.contains("assign a separate check task one adjacent scenario"), !hands);
            assert!(text.contains("nova-test-summary --source"));
            for what in ["in their hands", "check task", "start a task to fix it", "never leave it resting", "доведи всё до конца"] {
                assert!(text.contains(what), "a manager sees work through to the user: {what}: {text}");
            }
            assert!(text.contains(w::rests_open()), "it names the round's mark: {text}");
        }
    }
}
