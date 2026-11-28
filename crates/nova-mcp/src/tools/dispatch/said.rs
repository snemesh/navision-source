// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a task is told to the dispatcher: its state, where it runs, its
//! status in full and in a line, and times on the user's clock.

use nova_agent::{
    wire::{SessionInfo, State},
    Brief, PlanStatus,
};

/// Where session `info` runs, as the dispatcher says it: on the user's
/// model server, by its name, or on its CLI's subscription. Never the CLI
/// a server is reached through: told «through Claude», a dispatcher called
/// a task on the local model «Claude» (#705, seen by the eval).
pub(in crate::tools) fn runner(info: &SessionInfo) -> String {
    match &info.profile {
        Some(p) => format!("on «{p}» (the user's own model server)"),
        None => match info.account {
            Some(n) => format!("on the {} subscription #{n}", info.provider.label()),
            None => format!("on the {} subscription", info.provider.label()),
        },
    }
}

/// Where task `info` runs and its folder.
fn runs_on(info: &SessionInfo) -> String {
    format!("Runs {}; works in {}", runner(info), info.cwd)
}

/// One task in more detail, as `task_status` tells it (the dispatcher's
/// and a task's own about its subtasks).
pub(in crate::tools) fn status(b: &Brief, info: Option<&SessionInfo>) -> String {
    let mut out = vec![format!("Task {} «{}» — {}", b.id, b.title, state(b.state))];
    // Who does it and where, as the «Задачи» card shows: without it a
    // dispatcher told the user «Claude» of a task on a local model (#705).
    out.extend(info.map(runs_on));
    out.extend(b.goal.iter().flat_map(super::ledger::told));
    if let Some(p) = b.progress() {
        out.push(format!("Plan {}/{}:", p.done, p.total));
        for step in &b.plan {
            let mark = match step.status {
                PlanStatus::Done => "✓",
                PlanStatus::InProgress => "●",
                PlanStatus::Pending => "○",
            };
            out.push(format!("  {mark} {}", step.text));
        }
    }
    for w in &b.pending {
        let reason = w.reason.as_deref().map(|r| format!(" ({r})")).unwrap_or_default();
        // A question whole, options and all: in a line of 200 characters task 312's lost its options (2026-11-13).
        match w.asked.is_empty() {
            true => out.push(format!("Waits for permission [approval {}]: {}{reason}", w.id, w.what)),
            false => out.push(format!("Asks the user [approval {}], put it to them as it is:\n{}", w.id, w.asked)),
        }
    }
    if let Some(question) = super::status::asked(b) {
        out.push(format!(
            "Waits for the user's answer: it ended its turn asking in words (no card, nothing for answer_task): «{question}». Put it to \
             the user with its options; they answer in its chat — tell_task answers it only while your autopilot is on."
        ));
    }
    if let Some(at) = b.resume_at {
        out.push(format!(
            "Stopped by the subscription's limit; goes on by itself at {} (the service tells it to). Do not start it again or tell it anything \
             meanwhile: a new message cancels that.",
            local_clock(at)
        ));
    } else if let Some(error) = &b.error {
        out.push(format!("Error: {error}"));
    }
    if !b.earlier.is_empty() {
        // Its result may be here: a report, then a self-started turn's «the subagent is done» (subtask 335, 2026-11-13).
        out.push(format!("Its answers earlier in this work, before it went on by itself (a background job of its ended): {}", b.earlier));
    }
    if b.text_cut {
        // Not passed on as all of it: a dispatcher told the user a report up to its cut (323, 2026-11-13).
        out.push(format!("Latest answer, only its beginning (it is longer; ask the task for the part you need): {}", b.text));
    } else if !b.text.is_empty() {
        out.push(format!("Latest answer: {}", b.text));
    }
    if !b.last.is_empty() {
        out.push(format!("Last: {}", b.last));
    }
    out.join("\n")
}

/// A task in a line: «12 «тесты» — working, on «Local agent» (the user's
/// own model server), plan 2/5, now: тесты; last: ▸ $ cargo test». Where
/// it runs is in the line: with `tasks` alone a dispatcher could not say
/// who does a task and did not look further (#705, seen by the eval).
pub(in crate::tools) fn task_line(b: &Brief, info: Option<&SessionInfo>) -> String {
    let mut parts = vec![if b.queued { "queued for its model server" } else { state(b.state) }.to_string()];
    parts.extend(info.map(runner));
    if let Some(p) = b.progress() {
        parts.push(format!("plan {}/{}", p.done, p.total));
    }
    if let Some(step) = b.step() {
        parts.push(format!("now: {step}"));
    }
    if let Some(w) = b.pending.first() {
        parts.push(format!("waits for permission: {}", w.what));
    }
    if let Some(question) = super::status::asked(b) {
        parts.push(format!("waits for the user's answer: {question}"));
    }
    if let Some(at) = b.resume_at {
        // Not a failure: starting it again would only meet the limit, or do the work twice.
        parts.push(format!("stopped by the subscription's limit; goes on by itself at {} — do not start it again", local_clock(at)));
    } else if let Some(error) = &b.error {
        parts.push(format!("error: {error}"));
    }
    let last = if b.last.is_empty() { String::new() } else { format!("; last: {}", b.last) };
    format!("{} «{}» — {}{last}", b.id, b.title, parts.join(", "))
}

/// `at` (unix ms) on the user's clock: «18:02», or «07.11 18:02» on another day.
pub(in crate::tools) fn local_clock(at: i64) -> String {
    let Some(t) = nova_time::local_ms(at) else { return String::new() };
    clock_on(t, nova_time::today())
}

/// `t` on the wall clock as [`local_clock`] says it on day `today`.
fn clock_on(t: jiff::civil::DateTime, today: jiff::civil::Date) -> String {
    match t.date() == today {
        true => t.strftime("%H:%M").to_string(),
        false => t.strftime("%d.%m %H:%M").to_string(),
    }
}

pub(in crate::tools) fn state(s: State) -> &'static str {
    match s {
        State::Working => "working",
        State::Waiting => "waiting for permission",
        State::Idle => "idle (its turn is over)",
        State::Asleep => "asleep (its turn is over; it wakes up when told)",
        State::Unknown => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_reads_as_the_clock_today_and_with_its_day_before() {
        let wall = |s: &str| jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M", s).unwrap();
        let today = wall("2026-11-07 12:00").date();
        assert_eq!(clock_on(wall("2026-11-07 18:02"), today), "18:02");
        assert_eq!(clock_on(wall("2026-11-06 08:02"), today), "06.11 08:02");
    }
}
