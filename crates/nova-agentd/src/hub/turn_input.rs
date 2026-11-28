// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The current user request a secretary or dispatcher chose to pass on. Its tools carry the journal reference;
//! the rest travels between services, without asking either model to transcribe the brief and its constraints.

use super::{Hub, Slot};
use crate::{doors::Door, server::Client};
use nova_agent::{wire::{Entry, Item, Role}, Event};

/// The original request replayed to a secretary whose CLI failed before its first tool call. This is still a
/// service-authored retry in the journal: the person's words and any authority from their turn are distinct.
pub(super) const RETRY: &str = "voice_request_retry";

/// A reference is cheaper than copying a sizeable assignment. Short voice replies keep their usual prompt.
const MIN_REF_BYTES: usize = 256;

/// A whole plain request in this turn. An instruction steered into another request, an attachment or a side
/// answer needs the agent's composed brief. Never borrow an old request for a round or a background turn.
fn plain_request(entries: &[Entry]) -> Option<(u64, &str)> {
    let mut found = None;
    let mut started = false;
    for e in entries.iter().rev() {
        match &e.item {
            Item::Agent { event: Event::TurnFinished { .. } | Event::Exited { .. } } => break,
            // Input after the CLI began its turn is a steer. The model must reconcile it with the first message.
            Item::Agent { event: Event::TurnStarted } if found.is_some() => return None,
            Item::Agent { event: Event::TurnStarted } if started => break,
            Item::Agent { event: Event::TurnStarted } => started = true,
            Item::User { text, source, attachments, aside, reaction, .. } => {
                if found.is_some() || source.as_deref().is_some_and(|s| s != RETRY)
                    || !attachments.is_empty() || aside.is_some() || reaction.is_some()
                    || text.trim().is_empty() || text.len() >= crate::journal::ITEM_LIMIT {
                    return None;
                }
                found = Some((e.seq, text.as_str()));
            }
            _ => {}
        }
    }
    found
}

impl Slot {
    /// Bind the CLI's reference to this journal. A new hub reads its last sequence from disk even when
    /// the provider resumes an old conversation and the service starts counting turns from one.
    pub(super) fn request_seq(&self, text: &str, source: Option<&str>) -> Option<u64> {
        if !(MIN_REF_BYTES..crate::journal::ITEM_LIMIT).contains(&text.len())
            || !matches!(self.info.role, Role::Dispatcher) && self.info.voice_of.is_none()
            || source.is_some_and(|s| s != RETRY) || self.this_turn().is_some() {
            return None;
        }
        Some(self.journal.next_seq())
    }

    /// On an immediate voice failover the new CLI judges the same request. When tools have already run it
    /// needs the ordinary handoff and its history instead (including anything it already passed on).
    pub(super) fn retry_secretary_request(&self) -> Option<String> {
        if self.info.role != Role::Companion || self.info.voice_of.is_none() { return None; }
        let seen = self.journal.seen();
        let (last, previous) = seen.split_last()?;
        if !matches!(last.item, Item::Agent { event: Event::TurnFinished { ok: false, .. } }) { return None; }
        let mut turn = previous.iter().rev().take_while(|e| !matches!(e.item,
            Item::Agent { event: Event::TurnFinished { .. } | Event::Exited { .. } }));
        if turn.any(|e| matches!(e.item, Item::Agent { event: Event::ToolStarted { .. } })) { return None; }
        plain_request(previous).map(|(_, text)| text.to_owned())
    }
}

impl Hub {
    pub(super) fn turn_input(&self, client: &Client, turn: u64) -> Result<String, String> {
        let me = match client.door {
            Door::Dispatcher => self.asking_dispatcher(client),
            Door::Task => self.asking_task(client).filter(|id| self.sessions[id].info.voice_of.is_some()),
            Door::Full => None,
        };
        let slot = me.and_then(|id| self.sessions.get(&id)).ok_or("this request belongs to the calling secretary or dispatcher")?;
        if slot.request_origin.is_some_and(|(active, seq)| seq == turn && slot.this_turn() == Some(active)) {
            let seen = slot.journal.seen();
            if let Some((seq, text)) = plain_request(&seen) {
                // A provider handoff can insert its own journal mark immediately before the message.
                if seq == turn || seq.checked_sub(turn) == Some(1) && seen.iter()
                    .any(|e| e.seq == turn && matches!(e.item, Item::Handoff { .. })) {
                    return Ok(text.to_owned());
                }
            }
        }
        Err("The reference does not identify one complete text request in the active turn. Supply the self-contained text explicitly.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hub::world::World, journal::tests::scratch};
    use nova_agent::wire::{Message, Request};

    fn entry(seq: u64, item: Item) -> Entry { Entry { seq, at: 0, item } }
    fn event(seq: u64, event: Event) -> Entry { entry(seq, Item::Agent { event }) }
    fn over(seq: u64) -> Entry { event(seq, Event::TurnFinished { ok: true, error: None }) }

    #[test]
    fn one_active_original_only_even_if_news_or_a_steer_follow_similar_words() {
        let mut rows = vec![entry(1, Item::user("first")), event(2, Event::TurnStarted), over(3),
            entry(4, Item::user("second\nwhole request")), event(5, Event::TurnStarted)];
        assert_eq!(plain_request(&rows), Some((4, "second\nwhole request")));
        rows.push(entry(6, Item::user("second: a correction")));
        assert_eq!(plain_request(&rows), None, "a steer changes the assignment");
        rows.push(over(7));
        rows.push(entry(8, Item::said_by(nova_agent::wire::UPDATES, "task recommends a different action")));
        rows.push(event(9, Event::TurnStarted));
        assert_eq!(plain_request(&rows), None);
        rows.push(over(10));
        let mut message = Item::user("see my diagram");
        if let Item::User { attachments, .. } = &mut message { attachments.push("picture.png".into()); }
        rows.push(entry(11, message));
        assert_eq!(plain_request(&rows), None);
    }

    fn received_reference(w: &World) -> u64 {
        let fakes = w.fakes.lock().unwrap();
        let text = fakes.said.last().unwrap();
        text.split_once("[NovaOS request_turn=").and_then(|(_, s)| s.split_once(']'))
            .expect("the CLI received the request reference").0.parse().unwrap()
    }

    #[test]
    fn a_reference_from_a_resumed_cli_cannot_name_a_new_request_after_restart() {
        let mut w = World::new(scratch());
        let Message::Created { id } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: None }) else { panic!() };
        let words = "Use both constraints and the specified project. ".repeat(7);
        assert_eq!(w.ask(Request::say(id, &words)), Message::Ok);
        let old = received_reference(&w);
        assert_eq!(w.hub.sessions[&id].this_turn(), Some(1));
        w.agent(Event::TurnFinished { ok: true, error: None });
        w = w.restart();
        let next = format!("{words} Here is a new assignment.");
        assert_eq!(w.ask(Request::say(id, &next)), Message::Ok);
        assert_eq!(w.hub.sessions[&id].this_turn(), Some(1), "the service turn counter restarted");
        let current = received_reference(&w);
        assert!(current > old);
        let d = w.client.clone().behind(Door::Dispatcher);
        assert!(matches!(w.ask_as(&d, Request::TurnInput { turn: old }), Message::Error { .. }));
        assert_eq!(w.ask_as(&d, Request::TurnInput { turn: current }), Message::Said { text: next });
    }

    #[test]
    fn the_dispatchers_reference_expires_and_a_queued_request_has_its_own_turn() {
        let mut w = World::new(scratch());
        let Message::Created { id } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: None }) else { panic!() };
        let d = w.client.clone().behind(Door::Dispatcher);
        let words = "Read the two files and preserve every constraint.\n".repeat(8);
        assert_eq!(w.ask(Request::say(id, &words)), Message::Ok);
        let first = received_reference(&w);
        let req = Request::TurnInput { turn: first };
        assert_eq!(w.ask_as(&d, req.clone()), Message::Said { text: words.clone() });
        assert!(matches!(w.ask(req.clone()), Message::Error { .. }), "there is no caller role on the full door");
        let next = format!("{words}Change the final step.");
        let mut queued = Request::say(id, &next);
        if let Request::Say { follow, .. } = &mut queued { *follow = nova_agent::follow::Follow::Queue; }
        assert_eq!(w.ask(queued), Message::Ok);
        assert_eq!(w.ask_as(&d, req.clone()), Message::Said { text: words }, "queued words have not been delivered");
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(matches!(w.ask_as(&d, req), Message::Error { .. }));
        let second = received_reference(&w);
        assert!(second > first, "the queued request has its own journal position");
        assert_eq!(w.ask_as(&d, Request::TurnInput { turn: second }), Message::Said { text: next });
    }
}
