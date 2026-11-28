// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which entries of a journal are the work behind the conversation, not the conversation: the agent's steps and
//! thoughts, what the service tells a dispatcher of its tasks («`[обновления задач]`», «Обход задач»), another
//! session's message, the agent's quiet notes. A window folds each run of them between two things said to the person
//! into one line that opens on a click (`nova-brain-app`, `ui/transcript/work.rs`); the phone can take the same
//! runs. What the person reads stays: their words, the agent's words, cards and questions, pictures, diffs, the
//! turn's failures, the marks of a repeat, a handoff, the autopilot.

use crate::wire::{is_silent, Entry, Item, RESUMED, SILENT};
use crate::{step, Event, Tool};
use std::collections::HashMap;
use std::ops::Range;

/// Where an entry stands for the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Said or shown to the person: it parts two runs of the work.
    Person,
    /// The work behind it: folded.
    Work,
    /// Shows nothing (a step's end, a turn's start, «`[молчу]`»): it parts nothing.
    Quiet,
}

/// The agent's text so far keeps silent: «`[молчу]`», whole or on its way, or nothing yet.
pub fn silent_so_far(text: &str) -> bool {
    let t = text.trim();
    is_silent(t) || SILENT.starts_with(t)
}

/// Where the entry `item` stands.
pub fn part(item: &Item) -> Part {
    match item {
        // A repeat's run and the service going on after the limit are marks the person reads.
        Item::User { source: Some(s), reaction: None, .. } if s != crate::repeat::SOURCE && s != RESUMED => Part::Work,
        // The person's word as their voice passed it on: their own words are the talk's entry before it.
        Item::User { relayed: true, .. } => Part::Work,
        Item::User { .. } => Part::Person,
        Item::Agent { event } => event_part(event),
        Item::Answered { .. } | Item::Voiced { .. } | Item::Quick { .. } | Item::Unheard { .. } => Part::Quiet,
        _ => Part::Person,
    }
}

fn event_part(event: &Event) -> Part {
    match event {
        Event::Text { delta, .. } if silent_so_far(delta) => Part::Quiet,
        Event::Thinking { delta, .. } if delta.trim().is_empty() => Part::Quiet,
        Event::Thinking { .. } | Event::Compacted | Event::Mended { .. } => Part::Work,
        Event::ToolStarted { tool, .. } if step::hidden(tool) => Part::Quiet,
        // An edit shows what it changes as a diff: the person reads it.
        Event::ToolStarted { tool: Tool::Edit { files, .. }, .. } if !files.is_empty() => Part::Person,
        Event::ToolStarted { .. } => Part::Work,
        e @ Event::TurnFinished { ok, .. } => if *ok && !e.is_stop() { Part::Quiet } else { Part::Person },
        Event::Exited { code } => if *code == Some(0) { Part::Quiet } else { Part::Person },
        Event::Text { .. } | Event::Approval(_) | Event::Error(_) | Event::Installed(_) | Event::Rewound(_) | Event::Shots { .. } => Part::Person,
        _ => Part::Quiet,
    }
}

/// The runs of the work in `entries`: each from its first entry of the work to its last, the quiet ones between
/// them inside, the quiet ones after it outside. Two runs have something for the person between them.
pub fn runs(entries: &[Entry]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut run: Option<Range<usize>> = None;
    for (i, e) in entries.iter().enumerate() {
        match part(&e.item) {
            Part::Work => run = Some(run.map_or(i..i + 1, |r| r.start..i + 1)),
            Part::Person => out.extend(run.take()),
            Part::Quiet => {}
        }
    }
    out.extend(run);
    out
}

/// How each step of `entries` ended, by its id: one pass for all the runs' [`Tally::of`].
pub fn ends(entries: &[Entry]) -> HashMap<&str, bool> {
    entries
        .iter()
        .filter_map(|e| match &e.item {
            Item::Agent { event: Event::ToolFinished { id, ok, .. } } => Some((id.as_str(), *ok)),
            _ => None,
        })
        .collect()
}

/// What a run of the work holds, for its line.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Tally {
    /// What the service told a dispatcher of its tasks.
    pub updates: usize,
    /// Messages from elsewhere: another session, the merge train.
    pub messages: usize,
    /// The person's words as their voice passed them on (`Item::User`'s `relayed`).
    pub relayed: usize,
    /// The agent's steps, its subagents among them; how many failed, how many still run.
    pub steps: usize,
    pub failed: usize,
    pub running: usize,
    /// The agent's thoughts and quiet notes.
    pub thoughts: usize,
    pub notes: usize,
}

impl Tally {
    /// What `entries[run]` holds; `ended`: how each step ended by its id (`ToolFinished`'s `ok`), read once from the
    /// whole journal ([`ends`]) for all its runs — built anew for each run, a long chat's frame went quadratic (#2093).
    pub fn of(entries: &[Entry], run: Range<usize>, ended: impl Fn(&str) -> Option<bool>) -> Tally {
        let mut t = Tally::default();
        for e in &entries[run] {
            if part(&e.item) != Part::Work {
                continue;
            }
            match &e.item {
                Item::User { source: Some(s), .. } if s == crate::wire::UPDATES => t.updates += 1,
                Item::User { relayed: true, .. } => t.relayed += 1,
                Item::User { .. } => t.messages += 1,
                Item::Agent { event: Event::ToolStarted { id, .. } } => {
                    t.steps += 1;
                    match ended(id) {
                        Some(false) => t.failed += 1,
                        None => t.running += 1,
                        Some(true) => {}
                    }
                }
                Item::Agent { event: Event::Thinking { .. } } => t.thoughts += 1,
                _ => t.notes += 1,
            }
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(items: Vec<Item>) -> Vec<Entry> {
        items.into_iter().enumerate().map(|(i, item)| Entry { seq: i as u64 + 1, at: 0, item }).collect()
    }
    fn agent(event: Event) -> Item {
        Item::Agent { event }
    }
    fn text(t: &str) -> Item {
        agent(Event::Text { id: "m".into(), delta: t.into() })
    }
    fn tool(id: &str) -> Item {
        agent(Event::ToolStarted { id: id.into(), tool: Tool::Other { name: "dispatch · check_back".into(), input: serde_json::json!({}) } })
    }
    fn ended(id: &str, ok: bool) -> Item {
        agent(Event::ToolFinished { id: id.into(), ok, output: String::new() })
    }
    fn updates(t: &str) -> Item {
        Item::said_by(crate::wire::UPDATES, format!("[обновления задач]\n{t}"))
    }
    fn done() -> Item {
        agent(Event::TurnFinished { ok: true, error: None })
    }

    /// The dispatcher's journal of a morning: updates it answered with silence fold into one run
    /// with the steps around them; what it said aloud and the user's words part the runs.
    #[test]
    fn updates_steps_and_silences_fold_between_what_the_person_reads() {
        let e = entries(vec![
            Item::user("Прогони тесты"),
            tool("a"), ended("a", true),
            text("Поставила задачу."),
            done(),
            updates("Задача 2: план 1/5"), text("[молчу]"), done(),
            updates("Обход задач"), tool("b"), ended("b", false), text(SILENT), done(),
            updates("Задача 2: готово"),
            text("Тесты прошли."),
            done(),
        ]);
        assert_eq!(runs(&e), vec![1..2, 5..14], "the quiet end of a turn after a run stays out of it");
        let ends = ends(&e);
        let t = Tally::of(&e, 5..14, |id| ends.get(id).copied());
        assert_eq!((t.updates, t.steps, t.failed, t.running), (3, 1, 1, 0));
    }

    #[test]
    fn what_the_person_reads_is_never_work() {
        let edit = Tool::Edit { path: "/x".into(), diff: None, files: vec![crate::FileDiff::default()] };
        for item in [
            Item::user("да"),
            Item::said_by(crate::repeat::SOURCE, "[повтор · запуск 2]\nНайди баги."),
            Item::said_by(RESUMED, "продолжай"),
            text("Готово."),
            agent(Event::ToolStarted { id: "e".into(), tool: edit }),
            agent(Event::TurnFinished { ok: false, error: Some("boom".into()) }),
            agent(Event::TurnFinished { ok: false, error: None }),
            agent(Event::Error("нет сети".into())),
            agent(Event::Exited { code: Some(1) }),
        ] {
            assert_eq!(part(&item), Part::Person, "{item:?}");
        }
        assert_eq!(part(&Item::said_by(crate::publish::PEER, "мост")), Part::Work);
        let bookkeeping = Tool::Other { name: "ToolSearch".into(), input: serde_json::json!({}) };
        assert_eq!(part(&agent(Event::ToolStarted { id: "t".into(), tool: bookkeeping })), Part::Quiet);
    }

    #[test]
    fn silence_on_its_way_shows_nothing() {
        for t in ["", " ", "[", "[мол", "[молчу]", " [молчу] "] {
            assert!(silent_so_far(t), "{t:?}");
        }
        for t in ["[молчу] нет", "Молчу", "[x]"] {
            assert!(!silent_so_far(t), "{t:?}");
        }
    }

    #[test]
    fn a_step_without_its_end_still_runs() {
        let e = entries(vec![tool("a"), agent(Event::Thinking { id: "t".into(), delta: "хм".into() }), tool("b"), ended("a", true)]);
        assert_eq!(runs(&e), vec![0..3]);
        let ends = ends(&e);
        let t = Tally::of(&e, 0..3, |id| ends.get(id).copied());
        assert_eq!((t.steps, t.running, t.thoughts), (2, 1, 1));
    }
}
