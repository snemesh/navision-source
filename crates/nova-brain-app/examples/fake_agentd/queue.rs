// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! With `--queue`, the queue over the composer ([`nova_agent::follow`]):
//! session 22 works with two messages queued (one with a file), 23 rests
//! with its queue held since the user stopped it — the scene of
//! `scripts/brain-queue-look`. A message said to a working chat is queued
//! or steered as asked; the queue's buttons do what the service does,
//! without the turns between.

use super::*;
use nova_agent::follow::{Follow, QueueAction, Queued};
use nova_agent::aside::Carried;

pub(crate) const WORKING: u64 = 22;
pub(crate) const HELD: u64 = 23;

pub(crate) fn with_queue(w: &mut World) {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let nova = format!("{home}/projects/NovaOS");
    let queued = vec![
        Queued { delivery: None,
            n: 1, text: "После этого прогони cargo clippy по nova-brain".into(), attachments: vec![], aside: None, reaction: None },
        Queued { delivery: None,
            n: 2, text: "И посмотри на снимок: кнопка «Отправить» уехала вправо".into(), attachments: vec![format!("{home}/shot.png")], aside: None, reaction: None },
    ];
    let working = SessionInfo { queued, ..session(WORKING, Provider::CLAUDE, &nova, Some("claude-opus-4-5"), "Почини тест композера", State::Working) };
    let held_queue = vec![Queued { delivery: None, n: 1, text: "Теперь обнови docs/BRAIN-UI.md".into(), attachments: vec![], aside: None, reaction: None }];
    let held = SessionInfo { queued: held_queue, queue_held: true, judging: 0, ..session(HELD, Provider::CLAUDE, &nova, Some("claude-opus-4-5"), "Раздели window.rs", State::Idle) };
    w.sessions.insert(0, held);
    w.sessions.insert(0, working);
    let now = now_ms();
    let items = vec![
        Item::user("Почини тест the_send_button_hides_while_editing"),
        agent(Event::TurnStarted),
        agent(Event::Text { id: "q1".into(), delta: "Смотрю `ui/composer.rs`: кнопка прячется раньше, чем поле теряет фокус.".into() }),
        agent(Event::ToolStarted { id: "t1".into(), tool: Tool::Command { command: "cargo test -p nova-brain-app composer".into(), cwd: None } }),
    ];
    w.journals.insert(WORKING, journal(items, now));
    let items = vec![
        Item::user("Раздели window.rs на модули"),
        agent(Event::TurnStarted),
        agent(Event::Text { id: "h1".into(), delta: "Выношу прокрутку в `window/scroll/`.".into() }),
        agent(Event::TurnFinished { ok: false, error: Some("остановлено пользователем".into()) }),
    ];
    w.journals.insert(HELD, journal(items, now));
}

fn journal(items: Vec<Item>, now: i64) -> Vec<Entry> {
    let at = |k: usize| now - 60_000 + k as i64 * 1000;
    items.into_iter().enumerate().map(|(k, item)| Entry { seq: k as u64 + 1, at: at(k), item }).collect()
}

/// A message said while `id` works: queued, or taken into the turn.
/// `None` when it is not one (the agent rests, or it goes direct).
/// A side answer brought back (`aside`) goes with a steer as the service's does.
pub(crate) fn said(w: &mut World, id: u64, text: &str, files: &[String], follow: Follow, aside: Option<Carried>) -> Option<Message> {
    let busy = w.sessions.iter().any(|s| s.id == id && matches!(s.state, State::Working | State::Waiting));
    if !busy || follow.is_direct() {
        return None;
    }
    match follow {
        Follow::Steer => w.push(id, Item::User { relayed: false, aloud: None, delivery: None,
            text: text.into(), attachments: files.to_vec(), source: None, aside, reaction: None }, false),
        _ => queue(w, id, text, files, aside),
    }
    Some(Message::Ok)
}

fn queue(w: &mut World, id: u64, text: &str, files: &[String], aside: Option<Carried>) {
    if let Some(s) = w.info(id) {
        let n = s.queued.iter().map(|q| q.n).max().unwrap_or(0) + 1;
        s.queued.push(Queued { delivery: None,
            n, text: text.into(), attachments: files.to_vec(), aside, reaction: None });
    }
}

/// The queue's buttons: a message edited, removed or sent now.
pub(crate) fn act(w: &mut World, id: u64, n: u64, action: QueueAction) -> Message {
    let Some(s) = w.info(id) else { return Message::Error { message: format!("no session {id}") } };
    let Some(at) = s.queued.iter().position(|q| q.n == n) else {
        return Message::Error { message: "это сообщение уже ушло из очереди".into() };
    };
    match action {
        QueueAction::Edit { text } => s.queued[at].text = text,
        QueueAction::Remove => drop(s.queued.remove(at)),
        QueueAction::Now => {
            let q = s.queued.remove(at);
            w.push(id, Item::User { relayed: false, aloud: None, delivery: None,
                text: q.text, attachments: q.attachments, source: None, aside: q.aside, reaction: None }, false);
        }
    }
    Message::Ok
}

/// «Продолжить»: the queue goes on; its first message is said.
pub(crate) fn resume(w: &mut World, id: u64) -> Message {
    let Some(s) = w.info(id) else { return Message::Error { message: format!("no session {id}") } };
    s.queue_held = false;
    let first = (!s.queued.is_empty()).then(|| s.queued.remove(0));
    if let Some(q) = first {
        w.push(id, Item::User { relayed: false, aloud: None, delivery: None,
            text: q.text, attachments: q.attachments, source: None, aside: q.aside, reaction: None }, false);
        w.set_state(id, State::Working);
    }
    Message::Ok
}
