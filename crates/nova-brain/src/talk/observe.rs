// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the agent's journal brings to «Разговор»: its answers are spoken
//! as they stream in (or held back while nothing may be said, and then told
//! unheard, `super::unheard`), the turns it starts and ends mark where a
//! quick phrase is due (`super::quick`), and its approvals are announced
//! — once heard, and until then whenever they can be (`super::asks`),
//! those that waited from before the talk began too (`super::waited`).

use super::{Do, Event, Item, Reading, Talk, SILENT};
use crate::Entry;
use nova_agent::PAUSE_MICROPHONE;
use std::time::Instant;

impl Talk {
    /// The transcript of the session talked to: new answers are spoken.
    pub fn observe(&mut self, session: Option<u64>, transcript: &[Entry]) -> Vec<Do> {
        if !self.on {
            return Vec::new();
        }
        let mut out = Vec::new();
        if session != self.session {
            tracing::info!(from = ?self.session, to = ?session, speaking = self.speaking(), "talk: another session is talked to");
            out.extend(self.hush_all(Instant::now()));
            *self = Talk {
                on: true,
                mic: self.mic,
                since_ms: self.since_ms,
                session,
                next_ticket: self.next_ticket,
                said: std::mem::take(&mut self.said),
                spoke_at: self.spoke_at,
                heard_final: self.heard_final,
                heard_mark: self.heard_mark,
                heard_words: self.heard_words,
                phrase_in_echo: self.phrase_in_echo,
                phrase_began: self.phrase_began,
                onset: self.onset,
                echo_words: self.echo_words,
                user_talking: self.user_talking,
                echo: self.echo,
                broken: self.broken,
                again: self.again.take(),
                level: self.level,
                status: self.status.take(),
                // The pause is the user's microphone's, not a session's.
                held: self.held,
                paused_by: std::mem::take(&mut self.paused_by),
                // Whose it is, it says itself ([`super::cut_off`]).
                cut_off: self.cut_off,
                ..Talk::default()
            };
        }
        let from = transcript.partition_point(|e| e.at < self.since_ms);
        // History is never spoken, but a card in it that still waits is the user's to hear (#1550, [`super::waited`]).
        self.weigh_before(&transcript[..from]);
        for e in &transcript[from..] {
            self.last_seq = self.last_seq.max(e.seq);
            // The answer being read was given up by the CLI: its entry is that mark now (`follow::merge`, #1684).
            if let Item::Agent { event: Event::Dropped { .. } } = &e.item {
                let read = self.reading.and_then(|r| transcript.binary_search_by_key(&r.seq, |t| t.seq).ok());
                if read.is_some_and(|at| transcript[at].item == e.item) {
                    self.drop_reading(&mut out);
                }
            }
            // A text entry is whole once anything comes after it.
            // (The quick phrase's mark is the service's note of what was said: it ends nothing.)
            if self.reading.is_some_and(|r| e.seq > r.seq) && !matches!(e.item, Item::Quick { .. }) {
                self.close_reading(&mut out);
            }
            // One phrase for cards that come together; none for an ask to archive ([`nova_agent::cards`]).
            let announce = self.cards.announce(e);
            match &e.item {
                Item::User { source: None, .. } => {
                    if let Some(muted) = self.muted_after.filter(|m| e.seq > *m) {
                        self.muted_after = None;
                        // The silenced turn may still stream, seen in a later look: it stays unspoken (#1452).
                        self.unheld_after = Some(self.unheld_after.map_or(muted, |u| u.max(muted)));
                    }
                    self.ask_user(e.seq);
                    self.quick_asked(e.seq);
                }
                // The tasks' news starts a turn too: a quick phrase may be due.
                Item::User { source: Some(s), .. } if s == nova_agent::wire::UPDATES => self.quick_asked(e.seq),
                Item::Agent { event: Event::Text { delta, .. } } => {
                    let fed = self.fed.entry(e.seq).or_insert(0);
                    // «[молчу]», whole or on its way, is not spoken.
                    if *fed == 0 && SILENT.starts_with(delta.trim()) {
                        if delta.trim() == SILENT {
                            self.quick_close(e.seq);
                        }
                        continue;
                    }
                    let new = delta.get(*fed..).unwrap_or("");
                    *fed = delta.len();
                    let unheld = self.unheld_after.is_some_and(|u| e.seq <= u);
                    // Read again, nothing new: the turn goes on as it was.
                    if new.is_empty() {
                        continue;
                    }
                    if self.muted_after.is_some() || self.held || unheld {
                        self.quick_close(e.seq);
                        self.dropped.push_str(new);
                        continue;
                    }
                    let new = new.to_string();
                    if self.reading.is_none() {
                        // After a quick phrase the answer is a speech of its own, after a pause ([`quick`]).
                        self.quick_answered(e.seq);
                        self.reading = Some(Reading { seq: e.seq, ticket: None });
                        self.answer_from.get_or_insert(e.seq);
                    }
                    let ready = self.chunker.push(&new);
                    self.stream(ready, true, &mut out);
                }
                // The agent understood that the user wants it not to listen.
                Item::Agent { event: Event::ToolStarted { id, tool } } if tool.is_mcp(PAUSE_MICROPHONE) => {
                    if self.paused_by.insert(id.clone()) {
                        tracing::info!(call = %id, "talk: the agent paused the microphone");
                        out.extend(self.mic_off(Instant::now()));
                    }
                }
                Item::Agent { event: Event::TurnFinished { .. } } => {
                    if self.finished.insert(e.seq) {
                        self.waiting = false;
                        self.quick_close(e.seq);
                        // The CLI's cards went with the turn; the service's own wait past it ([`nova_agent::cards`]).
                        self.asked_ended(e.seq);
                        out.extend(self.unheard_dropped());
                    }
                }
                Item::Agent { event: Event::Approval(a) } if announce => self.card_came(a, e.seq, false),
                // Answered here, or in Claude's app the session is published in.
                Item::Answered { approval, .. } | Item::Agent { event: Event::Withdrawn { approval } } => self.asked_answered(approval, e.seq),
                // The agent gone, its questions went with it.
                Item::Agent { event: Event::Exited { .. } } => self.asked_ended(e.seq),
                _ => {}
            }
        }
        // A card whose phrase was not heard (nothing could be said then, or it was cut off) is told now that it can be.
        self.announce_owed(&mut out);
        self.tell_cut_off(transcript, &mut out);
        out
    }

}
