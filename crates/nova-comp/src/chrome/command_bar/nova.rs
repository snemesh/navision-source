// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Спросить Nova»: the command bar's link to `nova-agentd`. A thread of
//! its own makes a chat session with what Settings → Помощник chose, tells
//! it the question and follows its journal until the turn is over; the
//! entries come back through the event loop for the bar's
//! [`super::answer::Answer`]. A permission, or a question with options,
//! is answered over a connection of its own, on a short thread. Nothing here blocks the compositor, and
//! nothing runs once the turn is over: the session stays in `nova-agentd`,
//! and Помощник opens it.

use nova_agent::{
    client::Client,
    wire::{socket_path, Entry, Item, Message, Request},
    Autonomy, Decision, Event, Provider,
};
use smithay::reexports::calloop::channel;

/// What the link tells the bar; `ask` names the question it is about.
#[derive(Debug)]
pub struct Heard {
    pub ask: u64,
    pub what: What,
}

#[derive(Debug)]
pub enum What {
    /// The session was made and told the question.
    Session(u64),
    Entry(Entry),
    /// It could not be asked: the service is away, or refused.
    Failed(String),
}

/// What a new chat runs on (Settings → Помощник).
#[derive(Debug, Clone, PartialEq)]
pub struct Chat {
    pub provider: Provider,
    pub model: Option<String>,
    pub autonomy: Autonomy,
    pub cwd: String,
}

/// Ask `question` on a thread; what comes back goes to `heard`, tagged `ask`.
pub fn ask(ask: u64, question: String, chat: Chat, heard: channel::Sender<Heard>) {
    let spawned = nova_panic::spawn("nova-ask", move || {
        let tell = |what| heard.send(Heard { ask, what }).is_ok();
        if let Err(why) = follow(&question, chat, &tell) {
            tell(What::Failed(why));
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "the command bar cannot ask Nova");
    }
}

/// Make the session, tell it the question, pass its entries on until the
/// turn ends, the service goes, or the bar stops listening.
fn follow(question: &str, chat: Chat, tell: &dyn Fn(What) -> bool) -> Result<(), String> {
    let away = |e: std::io::Error| format!("служба помощника не отвечает ({e})");
    let (mut client, entries) = Client::connect(&socket_path(), None).map_err(away)?;
    let create = Request::Create { provider: chat.provider, cwd: chat.cwd, model: chat.model, autonomy: chat.autonomy, profile: None, role: Default::default(), parent: None };
    let id = match client.request(&create).map_err(|e| e.to_string())? {
        Message::Created { id } => id,
        other => return Err(format!("неожиданный ответ службы: {other:?}")),
    };
    client.request(&Request::Attach { id, after: 0 }).map_err(|e| e.to_string())?;
    client.request(&Request::say(id, question)).map_err(|e| e.to_string())?;
    if !tell(What::Session(id)) {
        return Ok(());
    }
    for (from, entry) in entries {
        if from != id {
            continue;
        }
        let over = ends_turn(&entry);
        if !tell(What::Entry(entry)) || over {
            break;
        }
    }
    Ok(())
}

/// The entry that ends the turn the question started.
fn ends_turn(entry: &Entry) -> bool {
    matches!(&entry.item, Item::Agent { event: Event::TurnFinished { .. } | Event::Exited { .. } })
}

/// Answer permission `approval` of session `id`, on a short thread.
pub fn answer(id: u64, approval: String, decision: Decision) {
    let spawned = nova_panic::spawn("nova-answer", move || {
        let sent = Client::connect(&socket_path(), None).and_then(|(mut c, _)| c.request(&Request::Answer { id, approval, decision }));
        if let Err(err) = sent {
            tracing::warn!(%err, id, "could not answer Nova's permission");
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "the command bar cannot answer Nova");
    }
}

/// Answer question `approval` of session `id` with `answers`, one per
/// question, on a short thread.
pub fn reply(id: u64, approval: String, answers: Vec<String>) {
    let spawned = nova_panic::spawn("nova-answer", move || {
        let sent = Client::connect(&socket_path(), None).and_then(|(mut c, _)| c.request(&Request::Reply { id, approval, answers }));
        if let Err(err) = sent {
            tracing::warn!(%err, id, "could not answer Nova's question");
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "the command bar cannot answer Nova");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_end_of_the_turn_ends_the_link() {
        let at = |event| Entry { seq: 1, at: 0, item: Item::Agent { event } };
        assert!(ends_turn(&at(Event::TurnFinished { ok: true, error: None })));
        assert!(ends_turn(&at(Event::Exited { code: None })));
        assert!(!ends_turn(&at(Event::TurnStarted)));
        assert!(!ends_turn(&Entry { seq: 1, at: 0, item: Item::user("?") }));
    }
}
