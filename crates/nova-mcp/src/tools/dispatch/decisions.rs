// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `decisions` and `ask_later`: what waits for the user now, in one
//! answer, and putting one such wait off at the user's word.
//!
//! 2026-11-14: two chats slept on a question («Влить его?», «Открыть
//! PR?»), and the dispatcher found them only by reading `task_status` of
//! all 36 open chats after the user asked. The service keeps the list
//! (`nova-agentd`'s `hub/decisions`, `Request::Decisions`): every session
//! in the dispatcher's reach that waits on a permission, a question card
//! or a question in words, with whether the dispatcher may pass the answer
//! on or only the user answers, in that chat. This asks and says.

use super::Dispatch;
use crate::tools::{text, Tool};
use nova_agent::{
    decisions::{Decision, Source},
    wire::{Message, Request},
};
use serde_json::Value;

/// The longest a decision is put off by the dispatcher: a week. Longer is
/// the user's own «Отложить до…» in the window.
const HOURS_MAX: i64 = 7 * 24;

impl Dispatch {
    pub(super) fn decision_tools(&self, id: &str) -> Vec<Value> {
        vec![
            Tool::new(
                "decisions",
                "Everything that waits for the user now, in one list: every task and chat you can see that waits on a permission, a \
                 question card or a question it ended its turn with in words — your tasks, their subtasks and the user's own chats — \
                 with what it asks, how long it waits, whether you may pass the user's answer on or only the user answers in that \
                 chat, and what the user put off. Call it when the user asks what waits for them or what is left to decide, and \
                 before you say that nothing waits. Returns at once.",
            )
            .read_only()
            .json(),
            Tool::new(
                "ask_later",
                "The user answered a task's or chat's waiting question with «позже», «не сейчас», «потом», «завтра» or the like: \
                 call this at once to put the question off. Your words alone put nothing off: without the call the question is \
                 brought to you and to the user again at every round. Put off, it is not told or shown as waiting until then, and \
                 comes back by itself with the question still open. Only at the user's word, never to quiet a question they have \
                 not heard, and not for a chat that waits for nothing. Returns at once.",
            )
            .arg("id", "integer", id)
            .arg("hours", "integer", "For how many hours, 1 to 168; «завтра» is about 16, «позже» 3.")
            .json(),
        ]
    }

    pub(super) fn decisions(&self) -> Result<Vec<Value>, String> {
        let list = self.reply(Request::Decisions, |m| match m {
            Message::Decisions { decisions } => Ok(decisions),
            other => Err(Box::new(other)),
        })?;
        Ok(vec![text(said(&list, now_ms()))])
    }

    pub(super) fn ask_later(&self, args: &Value) -> Result<Vec<Value>, String> {
        let id = self.task(args)?;
        let hours: i64 = match &args["hours"] {
            Value::String(s) => s.trim().parse().map_err(|_| format!("hours must be a whole number, not {s}"))?,
            _ => args["hours"].as_i64().ok_or("hours must be a whole number")?,
        };
        if !(1..=HOURS_MAX).contains(&hours) {
            return Err(format!("hours must be from 1 to {HOURS_MAX}"));
        }
        let until = now_ms() + hours * 3_600_000;
        self.done(Request::Snooze { id, until: Some(until) })?;
        Ok(vec![text(format!(
            "Put off until {}: it comes back by itself then, its question still open. The user can bring it back sooner in the Помощник.",
            super::local_clock(until)
        ))])
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// The list as the dispatcher reads it, as of `now` (Unix ms).
pub(super) fn said(list: &[Decision], now: i64) -> String {
    if list.is_empty() {
        return "Nothing waits for the user: no task or chat you can see waits on a permission or a question.".into();
    }
    let (active, deferred): (Vec<&Decision>, Vec<&Decision>) = list.iter().partition(|d| d.active());
    let mut out = Vec::new();
    if !active.is_empty() {
        out.push(format!("Waiting for the user now ({}), the longest wait first:", active.len()));
        out.extend(active.iter().map(|d| line(d, now)));
    }
    if !deferred.is_empty() {
        out.push(format!("Put off by the user ({}): still open, not to be brought up until then unless they ask:", deferred.len()));
        out.extend(deferred.iter().map(|d| line(d, now)));
    }
    out.join("\n")
}

fn line(d: &Decision, now: i64) -> String {
    let title = if d.title.trim().is_empty() { String::new() } else { format!(" «{}»", d.title.trim()) };
    let whose = match (d.dispatcher, d.yours, d.parent) {
        // The door shows a dispatcher only its own wait.
        (true, ..) => "your own question to the user, in your chat",
        (false, true, _) => "your task",
        (false, false, Some(_)) => "a task or subtask you did not start",
        (false, false, None) => "the user's own chat",
    };
    let approval = d.approval.as_deref().map(|a| format!(" [approval {a}]")).unwrap_or_default();
    let asks = match (d.source, d.text.is_empty()) {
        (_, true) => "waits for the user (its words stay on its model server)".to_string(),
        (Source::Permission, _) => format!("waits for permission{approval}: {}", d.text),
        (Source::Question, _) => format!("asks with a card{approval}: {}", d.text),
        (Source::Words | Source::Unknown, _) => format!("ended its turn asking in words (no card): «{}»", d.text),
    };
    let answer = match (d.yours, d.source) {
        // On autopilot too: the service refuses a dispatcher's answer to its own card or question.
        _ if d.dispatcher => "only the user answers it, in your chat; never answer it yourself or as if they had",
        // #1782: off autopilot the user answers it themselves; the service refuses the dispatcher's word.
        (true, Source::Words | Source::Unknown) => "put it to the user; they answer it in its chat (tell_task: only on your autopilot)",
        (true, _) => "put it to the user; they answer it on its card (answer_task: only on your autopilot)",
        (false, Source::Words | Source::Unknown) => {
            "tell the user that it waits; only they decide, and they answer it themselves, in that chat"
        }
        (false, _) => "tell the user that it waits; they answer it themselves, in that chat",
    };
    let told = match d.told {
        0 => String::new(),
        n => format!("; told to you in {n} rounds already"),
    };
    let until = d.deferred.map(|at| format!("; put off until {}", super::local_clock(at))).unwrap_or_default();
    // Counted rounds say it was told; the person may still not have heard it (hub/owed).
    let unheard = if d.unheard { "; the user did NOT hear it when you asked: ask it again" } else { "" };
    format!("{}{title} — {whose}, {asks}; waits {}{told}{unheard}{until}. {answer}.", d.id, waits(now - d.since))
}

/// How long, in words a model reads.
fn waits(ms: i64) -> String {
    let min = ms.max(0) / 60_000;
    match min {
        0 => "under a minute".into(),
        1..=59 => format!("{min} min"),
        60..=1439 => format!("{} h", min / 60),
        _ => format!("{} days", min / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::dispatch::tests::{said as answered, world};
    use crate::tools::ToolSet;

    fn decision(id: u64, source: Source, text: &str) -> Decision {
        Decision { id, title: "имена подписок".into(), source, text: text.into(), approval: None, since: 0, parent: None, yours: false, deferred: None, told: 0, unheard: false, dispatcher: false }
    }

    #[test]
    fn the_list_says_whose_each_wait_is_and_who_answers_it() {
        let hour = 3_600_000;
        let chat = decision(377, Source::Words, "Влить его?");
        let task = Decision { id: 355, parent: Some(195), yours: true, approval: Some("q1".into()), told: 2, ..decision(355, Source::Question, "Перезапустить окно? (варианты: да / нет)") };
        let later = Decision { deferred: Some(20 * hour), ..decision(374, Source::Words, "Открыть PR?") };
        let out = said(&[chat, task.clone(), later], 3 * hour);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "Waiting for the user now (2), the longest wait first:");
        assert!(lines[1].starts_with("377 «имена подписок» — the user's own chat, ended its turn asking in words (no card): «Влить его?»; waits 3 h."), "{}", lines[1]);
        assert!(lines[1].contains("only they decide") && !lines[1].contains("answer_task"), "never answer_task on the user's chat: {}", lines[1]);
        let card = Decision { approval: Some("a1".into()), ..decision(380, Source::Permission, "$ sudo apt install docker") };
        assert!(said(&[card], hour).ends_with("they answer it themselves, in that chat."), "a card in the user's chat is theirs alone");
        assert!(lines[2].contains("your task, asks with a card [approval q1]") && lines[2].contains("told to you in 2 rounds already") && lines[2].contains("they answer it on its card"), "{}", lines[2]);
        assert!(lines[3].starts_with("Put off by the user (1)") && lines[4].starts_with("374 ") && lines[4].contains("put off until"), "{out}");
        assert!(said(&[], 0).starts_with("Nothing waits for the user"));
        let unheard = Decision { unheard: true, ..task.clone() };
        assert!(said(&[unheard], hour).contains("did NOT hear it"), "told in rounds is not heard (hub/owed)");
        // B4: its own question, a card of its CLI or words its autopilot showed the person.
        let own = Decision { dispatcher: true, approval: Some("acp-7".into()), ..decision(1, Source::Permission, "tg send «Привет»") };
        let line = said(&[own], hour);
        assert!(line.contains("1 «имена подписок» — your own question to the user, in your chat, waits for permission [approval acp-7]"), "{line}");
        assert!(line.contains("only the user answers it") && !line.contains("answer_task") && !line.contains("tell_task"), "never its own to answer: {line}");
    }

    #[test]
    fn defer_puts_a_wait_off_for_the_hours_said_and_refuses_nonsense() {
        let (d, asked) = world(Vec::new());
        let out = answered(d.call("ask_later", &serde_json::json!({"id": 5, "hours": "3"})));
        assert!(out.starts_with("Put off until "), "{out}");
        let asked_now = asked.lock().unwrap();
        let Some(Request::Snooze { id: 5, until: Some(until) }) = asked_now.last() else { panic!("{asked_now:?}") };
        let ahead = until - now_ms();
        assert!((3 * 3_600_000 - 5_000..=3 * 3_600_000).contains(&ahead), "{ahead}");
        drop(asked_now);
        for hours in [0, 169, -1] {
            assert!(answered(d.call("ask_later", &serde_json::json!({"id": 5, "hours": hours}))).contains("hours must be"), "{hours}");
        }
    }

    #[test]
    fn a_reply_other_than_ok_is_no_put_off() {
        use crate::tools::dispatch::tests::Fake;
        let wrong = |_: &Request| Ok(nova_agent::wire::Message::Sessions { sessions: vec![], limits: vec![] });
        let d = super::Dispatch::new(Box::new(Fake { seen: Default::default(), reply: Box::new(wrong) }), Some(1));
        let out = answered(d.call("ask_later", &serde_json::json!({"id": 5, "hours": 3})));
        assert!(out.starts_with("error: unexpected reply"), "{out}");
    }

    #[test]
    fn both_tools_are_offered_and_say_when_to_use_them() {
        let (d, _) = world(Vec::new());
        let tools = serde_json::to_string(&d.tools()).unwrap();
        for what in ["\"decisions\"", "\"ask_later\"", "before you say that nothing waits", "Only at the user's word"] {
            assert!(tools.contains(what), "{what}");
        }
    }
}
