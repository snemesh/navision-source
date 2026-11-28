// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One addressed piece of evidence. The reader may open a finished command, a recorded diff or a turn's answer.
//! Only this session's journal may be loaded; authorization is checked again after the asynchronous read.

use super::{Hub, Slot};
use super::super::{guard::masked, Wants};
use crate::server::Client;
use nova_agent::{wire::{Entry, Item, Message}, Event, Tool};
use std::{fmt::Write, sync::mpsc::Sender};

impl Hub {
    fn evidence_slot(&self, client: &Client, dispatcher: u64, id: u64) -> Result<&Slot, String> {
        let who = self.audience(client, dispatcher)?;
        self.sessions.get(&id).filter(|s| self.in_summary(dispatcher, &s.info) && self.summary_words(who, &s.info))
            .ok_or_else(|| "no readable open task in this project at that address".into())
    }

    pub(in crate::hub) fn project_evidence(&mut self, client: &Client, dispatcher: u64, id: u64, seq: u64, reply: Sender<Message>)
        -> Result<Option<Message>, String> {
        let slot = self.evidence_slot(client, dispatcher, id)?;
        if seq == 0 || seq > slot.journal.last_seq() { return Err(format!("no recorded entry #{seq} in task {id}")); }
        let entries = slot.journal.entries();
        if slot.journal.covers(0) || entries.iter().any(|e| e.seq < seq && boundary(e)) {
            return self.evidence_now(client, dispatcher, id, seq).map(Some);
        }
        self.wait_for_journal(id, client, Wants::ProjectEvidence { dispatcher, seq }, reply);
        Ok(None)
    }

    pub(in crate::hub) fn evidence_now(&self, client: &Client, dispatcher: u64, id: u64, seq: u64) -> Result<Message, String> {
        let entries = self.evidence_slot(client, dispatcher, id)?.journal.entries();
        let at = entries.binary_search_by_key(&seq, |e| e.seq).map_err(|_| format!("no recorded entry #{seq} in task {id}"))?;
        let e = &entries[at];
        let text = record(&entries[..at], e).ok_or("this entry is not a recorded turn, command result or diff")?;
        Ok(Message::Said { text: format!("Task {id} · journal #{seq} · {} Unix ms\n{}", e.at, masked(&text)) })
    }
}

fn boundary(e: &Entry) -> bool {
    matches!(e.item, Item::User { .. } | Item::Agent { event: Event::TurnStarted | Event::TurnFinished { .. } })
}

fn record(before: &[Entry], e: &Entry) -> Option<String> {
    let Item::Agent { event } = &e.item else { return None };
    match event {
        Event::Error(text) => Some(format!("Turn error\n{text}")),
        event if event.is_stop() => Some("Turn stopped".into()),
        Event::TurnFinished { ok: false, error } => Some(format!("Turn failed\n{}", error.as_deref().unwrap_or(""))),
        Event::TurnFinished { ok: true, .. } => {
            let answer = before.iter().rev().take_while(|e| !boundary(e)).find_map(|e| match &e.item {
                Item::Agent { event: Event::Text { delta, .. } } if !delta.trim().is_empty() && !nova_agent::wire::is_silent(delta) => Some(delta.as_str()),
                _ => None,
            });
            Some(format!("Turn completed\n{}", answer.unwrap_or("")))
        }
        Event::ToolFinished { id, ok, output } => {
            let tool = before.iter().rev().take_while(|e| !boundary(e)).find_map(|e| match &e.item {
                Item::Agent { event: Event::ToolStarted { id: started, tool } } if started == id => Some(tool),
                _ => None,
            })?;
            let Tool::Command { command, .. } = tool else { return None };
            let text = if output.is_empty() {
                before.iter().rev().take_while(|e| !boundary(e) && !matches!(&e.item,
                    Item::Agent { event: Event::ToolStarted { id: started, .. } } if started == id)).find_map(|e| match &e.item {
                    Item::Agent { event: Event::ToolOutput { id: call, delta } } if call == id => Some(delta.as_str()),
                    _ => None,
                }).unwrap_or("")
            } else { output };
            Some(format!("Command {}\n$ {command}\n{text}", if *ok { "succeeded" } else { "failed" }))
        }
        Event::ToolStarted { tool: Tool::Edit { path, diff, files }, .. } if diff.is_some() || !files.is_empty() => {
            let mut out = format!("Recorded edit {path}");
            if let Some(diff) = diff { let _ = write!(out, "\n{diff}"); }
            for file in files {
                let _ = write!(out, "\n{} (+{}, -{})\n{}", file.path, file.added, file.removed, file.hunks);
                if file.cut { out.push_str("\n[diff shortened in journal]"); }
            }
            Some(out)
        }
        _ => None,
    }
}
