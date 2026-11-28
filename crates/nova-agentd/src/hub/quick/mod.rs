// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The quick voice of a voice talk (`nova_agent::quick`, «Быстрый голос»):
//! the window that talks with a dispatcher or a chat's voice by voice says
//! so ([`Request::Talk`]); then, each time the person's words or the
//! tasks' news start its turn, a small model is asked at once — beside the
//! agent, never in its way — for one live phrase, which goes to that
//! window alone ([`Message::Quick`]). The window says it only while the
//! turn has said nothing yet, and tells the service ([`Request::QuickSaid`]):
//! the agent is told it in its running turn, to go on from it, and the
//! journal keeps it. A talk paused, «Быстрый голос» off, no CLI for it, a
//! late phrase: silence, as before there was one. Nothing runs between
//! phrases: the talk's thread sleeps on its channel ([`voices`]).
//!
//! What the agent believes it said must be what the person heard. A CLI
//! that takes no note in a turn (Claude Code) is told the phrase ahead of
//! its next message instead ([`nova_agent::quick::said_before`]); and the
//! window says when the person did not hear an answer, or cut it off
//! ([`Request::Unheard`]): the agent is told at once in its running turn
//! where its CLI can take that, else ahead of its next message
//! ([`Hub::told_ahead`]), whatever it is — the person's words or the tasks'
//! news, sent, steered or queued. The journal is where it is kept
//! ([`Item::Quick`], [`Item::Unheard`], each marked `noted` when the turn
//! took it): what is still to be told is what stands after the last
//! message to the agent, so a restart of the service loses none of it and
//! the next message takes it once.
//!
//! [`Request::Talk`]: nova_agent::wire::Request::Talk
//! [`Request::QuickSaid`]: nova_agent::wire::Request::QuickSaid
//! [`Message::Quick`]: nova_agent::wire::Message::Quick
//! [`Request::Unheard`]: nova_agent::wire::Request::Unheard

mod act;
mod away;
mod known;
pub mod log;
mod rest;
mod voices;

pub use log::Log as QuickLog;
pub use voices::{CliVoices, Place, Silent, Voices};

use super::{no_session, Hub};
use crate::server::Client;
use nova_agent::{
    quick::{context, note, said_before, unheard},
    role_agents::{AgentRef, AgentRole},
    roles::RoleModels,
    wire::{Item, Message, Role, State},
    Provider,
};
use voices::{Ask, Worker};

/// The phrases of a talk kept, the latest: the next is told them so as not
/// to say them again.
const SAID: usize = 6;
/// A phrase's letters kept at most: a window's word for one short phrase.
const PHRASE_CHARS: usize = 200;
/// The quick voice's effort when «Роли» chose none: a phrase, not a problem.
const EFFORT: &str = "low";
/// Notes told ahead of a message at most, the latest: one per thing the
/// agent missed (a phrase said for it, an answer not heard); between two
/// messages there are seldom more than two, and older ones matter less.
const UNTOLD: usize = 4;
/// Letters of an answer not heard told back at most: enough for the agent
/// to know which answer and what of it, not a second copy of a long one.
const UNHEARD_CHARS: usize = 600;

/// A session's talk by voice, as its window said.
#[derive(Default)]
pub(super) struct Talk {
    /// The window that talks; none: nobody does.
    client: Option<Client>,
    /// Its microphone is paused: the person talks to someone else.
    paused: bool,
    /// The turn a phrase was last asked for: another's is not given or kept.
    turn: u64,
    /// The journal's seq of the message that phrase is on ([`about`]).
    about: u64,
    /// The turn number the agent's latest message began at: phrases of the
    /// turns after it (the first, the one on its first tool) are of that message.
    began: u64,
    said: Vec<String>,
    worker: Option<Worker>,
    /// The turn's phrase on what was started is asked ([`act`]).
    acted: bool,
    /// The journal's seq from which the running turn's answer is not said
    /// aloud: the person said new words over it ([`rest`]).
    deaf: Option<(u64, usize)>,
    /// What the turn wrote while nobody listened, up to the talk coming back on in it: from there the window hears
    /// it again, so the rest ends there ([`rest`], #1717).
    unheard_before: Option<String>,
    /// The turn's rest the service journaled as unheard itself ([`rest`]): the window's later
    /// word for the same text is not journaled twice.
    rest: Option<String>,
    /// A phrase was asked while the agent was still being prepared: it is asked once the agent has started, with the
    /// soul it started with ([`Hub::quick_started`]); asked before, it had no manner (the soul comes with the start).
    after_start: bool,
}

impl Talk {
    /// Someone talks with it by voice, the microphone on or paused: a
    /// restart of the service would cut the talk ([`super::drain`]).
    pub(super) fn on(&self) -> bool {
        self.client.is_some()
    }

    /// Someone talks with it by voice now, the microphone on.
    pub(super) fn live(&self) -> bool {
        self.client.is_some() && !self.paused
    }

    /// Someone talks with it by voice, and their microphone is paused:
    /// nothing said now is heard ([`super::decisions::repeat`]).
    pub(super) fn paused(&self) -> bool {
        self.client.is_some() && self.paused
    }

    /// Tell the window that talks `message` of the service's own (a task
    /// took the answer said aloud, #605); none talks: nobody hears it.
    pub(super) fn push(&mut self, message: &nova_agent::wire::Message) {
        let Some(client) = &self.client else { return };
        if !client.send(serde_json::to_string(message).unwrap_or_default()) {
            self.end();
        }
    }

    /// [`Talk::push`] of what only a holder that reads it is sent ([`Client::not_said`], the phone's lease): a
    /// window holds the talk, or nobody does — nobody hears it.
    pub(super) fn push_to_phone(&mut self, message: &nova_agent::wire::Message) {
        if self.client.as_ref().is_some_and(|c| c.not_said) {
            self.push(message);
        }
    }

    /// Nobody talks any more: the thread and the CLI it kept go. The rest of a
    /// turn the window said will not be heard stays marked: turned off
    /// mid-answer, the person hears none of it ([`rest`]).
    fn end(&mut self) {
        let (deaf, unheard_before) = (self.deaf.take(), self.unheard_before.take());
        *self = Talk { turn: self.turn, began: self.turn, deaf, unheard_before, ..Talk::default() };
    }

    /// A message went to the agent — the person's, the tasks' news, a round, a
    /// plan's step: a new turn. A phrase asked for the one before is no more
    /// its own, and a turn that was not asked a first phrase (the service
    /// keeps silent in rounds) is not asked one on its first tool either;
    /// [`Hub::quick_ask`] undoes that for the turns it speaks in.
    pub(super) fn message_sent(&mut self) {
        if self.turn != self.began {
            // A phrase was asked for the message before: it, still on its way, is not this one's.
            self.turn += 1;
        }
        self.began = self.turn;
        self.acted = true;
    }
}

impl Hub {
    /// `client` talks with session `id` by voice (`on`), its microphone
    /// `paused`, or no longer does.
    pub(super) fn talk(&mut self, client: &Client, id: u64, on: bool, paused: bool, now: std::time::Instant) -> Result<(), String> {
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        if !matches!(slot.info.role, Role::Dispatcher | Role::Companion) {
            return Err(format!("session {id} does not talk by voice"));
        }
        let talk = &mut slot.talk;
        let was_paused = talk.paused();
        if on {
            // A phone's lease learns it lost the talk to another client (the window, another phone).
            if let Some(taken) = talk.client.as_ref().filter(|c| c.id != client.id).and_then(|c| c.talk_taken.as_ref()) {
                let _ = taken.send(id);
            }
            if talk.client.is_none() {
                // On again over a turn whose rest nobody heard: from here the window hears it ([`rest`], #1717).
                talk.heard_again(slot.journal.entries());
            }
            talk.client = Some(client.clone());
            talk.paused = paused;
        } else if talk.client.as_ref().is_some_and(|c| c.id == client.id) {
            talk.end();
        }
        // Every client sees it ([`nova_agent::wire::SessionInfo::talk`]).
        slot.info.talk = slot.talk.on();
        tracing::info!(id, on, paused, "quick: a talk by voice");
        // Back from a pause: what was held for it goes ([`super::decisions::repeat`]).
        if was_paused && !self.sessions.get(&id).is_some_and(|s| s.talk.paused()) {
            self.talk_back(id, now);
        }
        Ok(())
    }

    /// Client `client` is gone: the talks it held end.
    pub(super) fn talks_gone(&mut self, client: u64) {
        for slot in self.sessions.values_mut() {
            if slot.talk.client.as_ref().is_some_and(|c| c.id == client) {
                slot.talk.end();
                slot.info.talk = false;
            }
        }
    }

    /// Session `id`'s turn started with what its journal ends with — the
    /// person's words, the tasks' news: ask its talk's quick voice for a
    /// phrase, if a window talks with it, unpaused, and «Быстрый голос» is on.
    pub(super) fn quick_ask(&mut self, id: u64) {
        if !self.sessions.get(&id).is_some_and(|s| s.talk.client.is_some() && !s.talk.paused) {
            return;
        }
        let models = (self.models)();
        if models.quick_off {
            return;
        }
        let Some(place) = self.quick_place(id, &models, "quick voice") else {
            if let Some(slot) = self.sessions.get_mut(&id) {
                slot.talk.worker = None;
            }
            return;
        };
        let (voices, inbox) = (self.quick_voices.clone(), self.inbox.clone());
        // What the person waits on now, from the live state: the talk's lines may be out of date.
        let known = self.known(id);
        let manner = self.soul_quick(id);
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let seen = slot.journal.seen();
        let Some(mut ctx) = context(&seen, &slot.talk.said) else { return };
        ctx.known = known;
        ctx.manner = manner;
        let preparing = slot.agent.as_ref().is_some_and(|a| a.preparing());
        let talk = &mut slot.talk;
        if talk.worker.as_ref().is_none_or(|w| w.place != place) {
            // «Роли» chose another since: the old one (and its CLI) goes.
            talk.worker = Worker::start(id, place, voices, inbox);
        }
        // The soul in force comes with the agent's start: the phrase waits for it, its CLI already opening.
        talk.after_start = preparing;
        if preparing {
            return;
        }
        talk.turn += 1;
        talk.about = about(&seen);
        talk.acted = false;
        let turn = talk.turn;
        if talk.worker.as_ref().is_some_and(|w| !w.ask(Ask { turn, ctx })) {
            talk.worker = None;
        }
    }

    /// Session `id`'s agent was prepared (`started`, or failed to start): the phrase asked meanwhile is asked now, with
    /// the soul it started with; a start that failed has no turn to speak over.
    pub(super) fn quick_started(&mut self, id: u64, started: bool) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        if std::mem::take(&mut slot.talk.after_start) && started {
            self.quick_ask(id);
        }
    }

    /// Where the quick voice runs: «Роли»' choice (its fallback when it
    /// cannot work now), else Haiku on the talk's Claude login — Codex's
    /// fast model when Claude Code cannot work now, or is not there
    /// ([`Place::instead`], found out on the talk's thread).
    pub(super) fn quick_place(&self, id: u64, models: &RoleModels, call: &str) -> Option<Place> {
        let info = &self.sessions.get(&id)?.info;
        let at = |agent: AgentRef| {
            let server = agent.profile.is_some();
            let model = models.quick.get(agent.provider).filter(|_| !server).map(String::from);
            let effort = (!server).then(|| models.efforts.quick.get(agent.provider).unwrap_or(EFFORT).to_string());
            Place { agent, model, effort, instead: None }
        };
        let available = |place: &Place| {
            let agent = &place.agent;
            let model = place.model.as_deref().or_else(|| nova_agent::roles::fast_model(agent.provider));
            agent.profile.is_some() || self.side_available(id, call, (agent.provider, agent.account), model)
        };
        if let Some(role) = models.agents.of(AgentRole::Quick) {
            let primary = at(role.agent.clone());
            let primary_available = available(&primary);
            if !primary_available || !self.works(&primary.agent) {
                if let Some(fallback) = role.fallback.as_ref().filter(|a| self.works(a)).cloned().map(at).filter(available) {
                    return Some(fallback);
                }
            }
            return primary_available.then_some(primary);
        }
        let login = |provider| at(AgentRef::login(provider, self.side_account(info, provider, models)));
        let claude = login(Provider::CLAUDE);
        let codex = login(Provider::CODEX);
        let codex = available(&codex).then_some(codex);
        if available(&claude) {
            Some(Place { instead: codex.map(Box::new), ..claude })
        } else {
            codex
        }
    }

    /// The phrase of session `id`'s `turn` came: to the window that talks,
    /// if that turn is the latest and its agent still thinks over it.
    pub(crate) fn on_quick(&mut self, id: u64, turn: u64, phrase: Option<String>) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let Some(text) = phrase else { return };
        if turn != slot.talk.turn || slot.info.state != State::Working {
            tracing::info!(id, turn, "quick: a phrase too late for its turn");
            return;
        }
        // The person spoke again while it was made (their words went into the running turn):
        // said now, it would answer what they said before (live 14.11, five phrases).
        let about = slot.talk.about;
        // Also when they are held behind the agent's streaming words ([`crate::journal::Journal::seen`], #1592).
        if slot.journal.seen().iter().rev().take_while(|e| e.seq > about).any(|e| matches!(e.item, Item::User { source: None, .. })) {
            tracing::info!(id, turn, about, "quick: the person spoke after what the phrase is on; not given");
            return;
        }
        let Some(client) = &slot.talk.client else { return };
        let line = serde_json::to_string(&Message::Quick { id, turn, text, about }).unwrap_or_default();
        if !client.send(line) {
            slot.talk.end();
        }
    }

    /// The window said the phrase of session `id`'s `turn`: its agent is
    /// told it in the running turn, and the journal keeps it.
    pub(super) fn quick_said(&mut self, id: u64, turn: u64, text: &str) -> Result<(), String> {
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        let text: String = text.trim().chars().take(PHRASE_CHARS).collect();
        // Of this message's turns, not only the latest: its first tool may have started
        // a second phrase's turn while the person heard the first.
        if turn <= slot.talk.began || turn > slot.talk.turn || text.is_empty() {
            return Ok(());
        }
        // The agent spoke meanwhile (its words were on their way to the window): the
        // phrase came first there, but here its note and mark would land in the answer.
        let since = slot.journal.entries().iter().rev().take_while(|e| !matches!(e.item, Item::User { .. }));
        if since.into_iter().any(|e| matches!(e.item, Item::Agent { event: nova_agent::Event::Text { .. } })) {
            // Not noted nor journaled (its mark would sit in the answer), but the next phrase
            // is told not to repeat what the person heard.
            slot.talk.said.push(text);
            if slot.talk.said.len() > SAID {
                slot.talk.said.remove(0);
            }
            tracing::info!(id, turn, "quick: said as the answer began; not noted");
            return Ok(());
        }
        slot.talk.said.push(text.clone());
        if slot.talk.said.len() > SAID {
            slot.talk.said.remove(0);
        }
        // Claude Code takes no note in a turn: its answer goes on by the rule it was given,
        // and it hears what was said for it ahead of its next message.
        let noted = match slot.agent.as_ref().map(|a| a.note(&note(&text))) {
            Some(Ok(true)) => true,
            other => {
                let err = other.and_then(Result::err).map(|e| e.to_string());
                tracing::info!(id, turn, ?err, "quick: the agent is told what was said with its next message");
                false
            }
        };
        if noted {
            tracing::info!(id, turn, "quick: the agent is told what was said");
        }
        slot.record(Item::Quick { text, noted });
        Ok(())
    }

    /// The window talking with session `id` says the person did not hear
    /// `text` of its agent's answer (`cut`: they heard its start): the agent
    /// is told in its running turn if its CLI can take that, else ahead of
    /// its next message; the journal keeps it either way.
    pub(super) fn unheard(&mut self, id: u64, text: &str, cut: bool, rest: bool) -> Result<(), String> {
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        // A turn waiting on a card is under way too: its rest after the answer is as unheard.
        if rest && matches!(slot.info.state, State::Working | State::Waiting) {
            slot.talk.deaf = slot.journal.entries().last().map(rest::place);
        }
        let text = text.trim();
        if text.is_empty() {
            return Ok(());
        }
        // A secretary's thoughts: which the person heard, before the note is cut short ([`super::thoughts`]).
        if slot.info.voice_of.is_some() {
            slot.thoughts.unheard(text);
        }
        // Told already: the service took the turn's rest itself before the window said so. Only that
        // note of its own is a repeat, once: an answer said again and unheard again is told again.
        let own = slot.talk.rest.take();
        if own.as_deref().is_some_and(|own| rest::same(own, text)) {
            tracing::info!(id, "quick: the person did not hear the answer; the journal has it already");
            return Ok(());
        }
        // New words open another round; till then the window may still name that rest.
        if !rest {
            slot.talk.rest = own;
        }
        // Before the cut below: a question at its end must not go with it. Heard in part, only a
        // rest that asks owes a card: the part they did hear may have asked already.
        let asked = super::asks::unheard_put(text, cut);
        let count = text.chars().count();
        let text = match count > UNHEARD_CHARS {
            true => format!("{}…", text.chars().take(UNHEARD_CHARS).collect::<String>().trim_end()),
            false => text.to_string(),
        };
        let working = slot.info.state == State::Working;
        let noted = working && slot.agent.as_ref().is_some_and(|a| matches!(a.note(&unheard(&text, cut)), Ok(true)));
        tracing::info!(id, cut, chars = count, noted, "quick: the person did not hear the answer");
        slot.record(Item::Unheard { text, cut, noted });
        self.unheard_turn(id);
        if asked {
            self.owe_unheard(id);
        }
        Ok(())
    }

    /// What session `id`'s agent is to be told ahead of the message going
    /// to it now ([`nova_agent::quick::ahead`]): what its journal holds
    /// since its last message and no turn took — that message, once
    /// journaled, closes it.
    pub(super) fn told_ahead(&self, id: u64) -> Vec<String> {
        let Some(slot) = self.sessions.get(&id) else { return Vec::new() };
        untold(&slot.journal.seen())
    }
}

/// The seq of the last message to the agent in `entries` — what a phrase
/// asked now is on; 0: none.
fn about(entries: &[nova_agent::wire::Entry]) -> u64 {
    entries.iter().rev().find(|e| matches!(e.item, Item::User { .. })).map_or(0, |e| e.seq)
}

/// The notes still to be told of `entries`: after the last message to the
/// agent, the latest [`UNTOLD`], oldest first. A note given into a turn
/// (`noted`) is told again when that turn ended with no step of the agent
/// after it (a tool, thinking, another message — not more of the message it
/// interrupted): Codex takes a note at its next step, and one that reached it
/// as its turn ended is refused and dropped there (#1402). While the turn
/// still runs the note is with the agent.
fn untold(entries: &[nova_agent::wire::Entry]) -> Vec<String> {
    use nova_agent::Event;
    let start = entries.iter().rposition(|e| matches!(e.item, Item::User { .. })).map_or(0, |i| i + 1);
    // The answer's message being written, and the notes not yet known to be told: the words, and for
    // one given into the turn the message it interrupted — a step of the agent after it takes it.
    let mut message: Option<&str> = None;
    let mut notes: Vec<(String, Option<Option<&str>>)> = Vec::new();
    for e in &entries[start..] {
        match &e.item {
            // More of the message a note interrupted is no step: the note waits for the next one.
            Item::Agent { event: Event::Text { id, delta } } => {
                message = Some(id.as_str());
                if !delta.trim().is_empty() {
                    notes.retain(|n| !matches!(n.1, Some(at) if at != message));
                }
            }
            Item::Agent { event: Event::Thinking { delta, .. } } if delta.trim().is_empty() => {}
            Item::Agent { event: Event::Thinking { .. } | Event::ToolStarted { .. } } => notes.retain(|n| n.1.is_none()),
            // The turn is over: a note still with it was refused there, and is told with the next message.
            Item::Agent { event: Event::TurnFinished { .. } } => {
                notes.iter_mut().for_each(|n| n.1 = None);
                message = None;
            }
            Item::Quick { text, noted } => notes.push((said_before(text), noted.then_some(message))),
            Item::Unheard { text, cut, noted } => notes.push((unheard(text, *cut), noted.then_some(message))),
            _ => {}
        }
    }
    // A note still with a running turn is with the agent.
    let mut notes: Vec<String> = notes.into_iter().filter(|n| n.1.is_none()).map(|n| n.0).collect();
    let extra = notes.len().saturating_sub(UNTOLD);
    notes.drain(..extra);
    notes
}

impl super::Hub {
    /// The talks' quick phrases are said by `voices`.
    pub fn set_quick_voices(&mut self, voices: std::sync::Arc<dyn Voices>) {
        self.quick_voices = voices;
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod held_tests;
#[cfg(test)]
mod start_tests;
#[cfg(test)]
mod queued_tests;
#[cfg(test)]
mod news_tests;
