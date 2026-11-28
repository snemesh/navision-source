// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The activity projection (docs/phone/b2-activity.md): a journal entry as the phone that asked for activity
//! (`Activity`, `WatchActivity`) sees it — the text projection's words and turns, and besides them what the computer's
//! window shows: each step in the window's own words (`nova_agent::step`), a question or an approval where it was asked
//! and whether it still waits, how it was settled, the service's notes to the Dispatcher, a turn without news. Every
//! line has its secrets masked (`redact`) and its bound. Never sent: a step's output, a file's contents or diff, the
//! agent's thoughts, and what the window does not show (its bookkeeping, the quick voice's words, a subagent's steps).
//! One entry per journal entry, `Withheld` for the rest: the stream's boundary entry must exist for every seq.
use super::redact::hidden;
use nova_agent::{step, wire::{Entry, Item}, Decision, Event, Tool, QUESTION_TOOL};
use nova_phone::{activity::{AskKind, NoteKind, Settlement, StepKind, MAX_ID, MAX_LINE, MAX_NOTE}, Content, Entry as PhoneEntry};
use std::collections::HashSet;

/// What the owner knew when it attached: the approvals then pending, and the journal's last seq then. An approval
/// recorded after that was asked live and waits; one recorded before waits only if it was still pending.
#[derive(Clone, Debug, Default)]
pub(crate) struct Seen { pending: HashSet<String>, through: u64 }

impl Seen {
    pub(crate) fn new(pending: Vec<String>, through: u64) -> Self { Self { pending: pending.into_iter().collect(), through } }
    fn waits(&self, item: &str, seq: u64) -> bool { seq > self.through || self.pending.contains(item) }
}

/// How the owner projects the journal for one read or stream: text only (profile 1's `Entries`, `Watch`) or with
/// activity.
#[derive(Clone, Debug)]
pub(crate) enum Projection { Text, Activity(Seen) }

impl Projection {
    pub(crate) fn entry(&self, entry: Entry) -> PhoneEntry {
        match self {
            Self::Text => crate::phone::projection::entry(entry),
            Self::Activity(seen) => {
                let (seq, at) = (entry.seq, entry.at);
                PhoneEntry { seq, at, content: content(entry.item, seq, seen).unwrap_or(Content::Withheld) }
            }
        }
    }
    pub(crate) fn activity(&self) -> bool { matches!(self, Self::Activity(_)) }
}

fn content(item: Item, seq: u64, seen: &Seen) -> Option<Content> {
    match item {
        // The person's word as their voice passed it on: with the work, as the window keeps it; their own words are the
        // talk's entry before it.
        Item::User { text, relayed: true, .. } => clip(&hidden(text.trim()), MAX_NOTE).map(|text| Content::Note { kind: NoteKind::Updates, text }),
        Item::User { text, source: None, .. } => Some(Content::User { text }),
        // A talk with the session's voice, where the window shows it: the person's words and the voice's answer.
        Item::Voice { text, answer: false } => Some(Content::User { text }),
        Item::Voice { text, answer: true } => Some(Content::Text { text }),
        // What the window shows as a mark of its own (a repeat's run, the service going on after a limit) is not a note.
        Item::User { source: Some(s), .. } if s == nova_agent::repeat::SOURCE || s == nova_agent::wire::RESUMED => None,
        // The rest the service or another session told the agent: the window's compact note, head and lines.
        Item::User { text, source: Some(_), .. } => clip(&hidden(text.trim()), MAX_NOTE).map(|text| Content::Note { kind: NoteKind::Updates, text }),
        Item::Answered { approval, decision } => id(&approval).map(|item| Content::Settled { item, how: match decision {
            Decision::Allow => Settlement::Allowed, Decision::AllowSession => Settlement::AllowedForSession, Decision::Deny => Settlement::Denied,
        } }),
        Item::Agent { event } => agent(event, seq, seen),
        // The quick voice's words are heard, not written; «Охрана», autopilot, handoffs and asides are not projected yet.
        _ => None,
    }
}

fn agent(event: Event, seq: u64, seen: &Seen) -> Option<Content> {
    match event {
        // The Dispatcher keeping silent is not shown by the window either.
        Event::Text { delta, .. } if nova_agent::wire::is_silent(&delta) => None,
        Event::Text { delta, .. } => Some(Content::Text { text: delta }),
        Event::TurnStarted => Some(Content::TurnStarted),
        Event::TurnFinished { ok, .. } => Some(Content::TurnFinished { ok }),
        Event::ToolStarted { tool, .. } if step::hidden(&tool) => None,
        Event::ToolStarted { id: call, tool } => Some(Content::Step { call: id(&call)?, kind: kind(&tool), text: line(&said(&tool))? }),
        Event::ToolFinished { id: call, ok, .. } => Some(Content::StepEnded { call: id(&call)?, ok }),
        Event::Approval(a) => {
            let item = id(&a.id)?;
            let (kind, text) = asked(&item, &a.tool);
            Some(Content::Asked { open: seen.waits(&item, seq), item, kind, text: line(&text)? })
        }
        Event::Withdrawn { approval } => Some(Content::Settled { item: id(&approval)?, how: Settlement::Withdrawn }),
        Event::Stalled => Some(Content::Stalled),
        _ => None,
    }
}

/// What the window calls a step: a subagent by what it was asked to do, everything else by `step::label`.
fn said(tool: &Tool) -> String {
    match tool.subagent() {
        Some(sub) if !sub.description.trim().is_empty() => sub.description.to_string(),
        _ => step::label(tool),
    }
}

fn kind(tool: &Tool) -> StepKind {
    match tool {
        Tool::Command { .. } => StepKind::Command,
        Tool::Read { .. } => StepKind::Read,
        Tool::Edit { .. } => StepKind::Edit,
        Tool::Search { .. } => StepKind::Search,
        Tool::Web { .. } => StepKind::Web,
        _ if tool.subagent().is_some() => StepKind::Subagent,
        Tool::Other { name, .. } if name.starts_with("dispatch · ") || name.starts_with("subtasks · ") => StepKind::Tasks,
        Tool::Other { name, .. } if name.starts_with("nova · ") => StepKind::NovaOs,
        Tool::Other { .. } => StepKind::Other,
    }
}

/// What is asked and its line, by the rule of the card (`hub::phone_cards`): the Dispatcher's ask to archive, one
/// question, several, or a tool call to approve (in the window's words for the step).
fn asked(item: &str, tool: &Tool) -> (AskKind, String) {
    if nova_agent::archive_ask::is(item) { return (AskKind::ArchiveAsk, tool.summary()); }
    if matches!(tool, Tool::Other { name, .. } if name == QUESTION_TOOL) {
        let asked = nova_agent::question::questions(tool);
        return match asked.as_slice() {
            [one] if !one.multi => (AskKind::Question, one.text.clone()),
            many => (AskKind::Questions, nova_agent::question::told(many)),
        };
    }
    (AskKind::Approval, step::label(tool))
}

/// An id the phone can join on (a call's, a card's item), or nothing to show.
fn id(s: &str) -> Option<String> { (!s.is_empty() && s.len() <= MAX_ID && !s.chars().any(char::is_control)).then(|| s.to_string()) }

/// One line, secrets masked, within the bound.
fn line(text: &str) -> Option<String> { clip(&hidden(&text.split_whitespace().collect::<Vec<_>>().join(" ")), MAX_LINE) }

/// `text` cut to `limit` bytes at a character, «…» at the cut; nothing when it is blank.
fn clip(text: &str, limit: usize) -> Option<String> {
    if text.trim().is_empty() { return None; }
    if text.len() <= limit { return Some(text.to_string()); }
    let mut end = limit - '…'.len_utf8();
    while !text.is_char_boundary(end) { end -= 1; }
    Some(format!("{}…", &text[..end]))
}

#[cfg(test)]
#[path = "activity_tests.rs"]
mod tests;
