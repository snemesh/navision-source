// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A text-only projection: never serialize internal tools, file paths or approvals. It serves `Entries` and `Watch`
//! unchanged; what the window shows besides the words goes only to a phone that asks for it (`serve::activity`,
//! docs/phone/b2-activity.md).
use nova_agent::{wire::{Entry, Item}, Event};
use nova_phone::{Content, Entry as PhoneEntry};

pub fn entry(entry: Entry) -> PhoneEntry {
    let content = match entry.item {
        // The person's word as their voice passed it on: their own words are the talk's entry before it.
        Item::User { relayed: true, .. } => Content::Withheld,
        Item::User { text, source: None, .. } => Content::User { text },
        // A talk with the session's voice, where the window shows it: the person's words and the voice's answer.
        Item::Voice { text, answer: false } => Content::User { text },
        Item::Voice { text, answer: true } => Content::Text { text },
        Item::Agent { event: Event::Text { delta, .. } } => Content::Text { text: delta },
        Item::Agent { event: Event::TurnStarted } => Content::TurnStarted,
        Item::Agent { event: Event::TurnFinished { ok, .. } } => Content::TurnFinished { ok },
        _ => Content::Withheld,
    };
    PhoneEntry { seq: entry.seq, at: entry.at, content }
}
