// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's own chats in the dispatcher's `tasks`: work the user started
//! without it, on any model, so that the dispatcher can say where that
//! work is instead of guessing (2026-11-01: a chat on Local agent seemed
//! lost, and the dispatcher said «maybe archived»). It reads them
//! (`chat_status`) and archives one once its work is done (`close_chat`);
//! its door refuses anything else, and a chat on another model server comes
//! without its title (`nova-agentd`'s `door::seen_by`).

use nova_agent::wire::{Role, SessionInfo, State};

/// How far back a finished chat is still told of: the user asks about
/// today's and yesterday's work; older chats are in the sidebar.
const RECENT_MS: i64 = 3 * 24 * 3600 * 1000;
/// The most chats told of, the latest first: a list read in one breath.
const MOST: usize = 15;
/// The most told of with `all` (sorting out old chats): every one the
/// user keeps open, as far as one answer of a tool goes.
const MOST_ALL: usize = 120;

/// The lines about the user's chats in `sessions` (the dispatcher `me`'s
/// list) as of `now` (Unix ms); `all`: old finished ones too, for sorting
/// them out. `None` when there are none to tell.
pub(super) fn said(sessions: &[SessionInfo], me: Option<u64>, now: i64, all: bool) -> Option<String> {
    let mut chats: Vec<&SessionInfo> = sessions
        .iter()
        .filter(|s| s.role != Role::Dispatcher && Some(s.id) != me && !super::project::own(sessions, s.id, me))
        .filter(|s| me.is_some() || s.parent.is_none())
        .filter(|s| all || matches!(s.state, State::Working | State::Waiting) || now - s.updated <= RECENT_MS)
        .collect();
    if chats.is_empty() {
        return None;
    }
    chats.sort_by_key(|s| std::cmp::Reverse(s.updated));
    let most = if all { MOST_ALL } else { MOST };
    let lines: Vec<String> = chats.iter().take(most).map(|s| line(s, sessions, now)).collect();
    let more = chats.len().saturating_sub(most);
    let more = match (more, all) {
        (0, _) => String::new(),
        (n, true) => format!("\n…and {n} more in the sidebar."),
        (n, false) => format!("\n…and {n} more: tasks with all lists them all."),
    };
    let older = if all { "" } else { " Finished chats older than three days are left out: tasks with all lists them too." };
    Some(format!(
        "The user's own chats and other dispatchers' tasks, not yours: chat_status reads one whole (its subtasks too), close_chat \
         archives one once its work is done, when the user asks to tidy up; telling, answering and stopping them are the user's (the \
         Помощник's sidebar and its «{}» page).{older}\n{}{more}",
        nova_agent::words::tasks_page(),
        lines.join("\n")
    ))
}

/// «102 «Демо на Rust» — idle (its turn is over), on «Local agent», in ~/projects, changed 2 h ago».
fn line(s: &SessionInfo, sessions: &[SessionInfo], now: i64) -> String {
    let on = super::runner(s);
    let title = if s.title.trim().is_empty() {
        match &s.profile {
            Some(_) => "(its words stay on that server)".to_string(),
            None => "(no message yet)".to_string(),
        }
    } else {
        format!("«{}»", s.title)
    };
    // Whose it is: a dispatcher's task, or a subtask the user's chat started.
    let task = match s.parent.map(|p| (p, sessions.iter().find(|o| o.id == p).map(|o| o.role))) {
        None => String::new(),
        Some((_, Some(Role::Dispatcher))) => ", a task of another dispatcher".to_string(),
        Some((p, Some(_))) => format!(", a subtask of chat {p}"),
        Some((p, None)) => format!(", a subtask of {p}"),
    };
    let limit = s.resume_at.map(|at| format!(", stopped by the subscription's limit: goes on by itself at {}", super::local_clock(at))).unwrap_or_default();
    // A question it ended its turn with (2026-11-14: «idle (its turn is over)» hid two chats that waited on one).
    let state = match s.asks.as_deref().filter(|_| s.waits_for_user()) {
        Some(question) if !s.title.trim().is_empty() => format!("waits for the user's answer: «{question}»"),
        Some(_) => "waits for the user's answer".to_string(),
        None => super::state(s.state).to_string(),
    };
    format!("{} {title} — {state}{limit}, {on}, in {}{task}, changed {}", s.id, s.cwd, ago(now - s.updated))
}

/// How long ago, in words a model reads: «just now», «12 min ago», «3 h ago», «2 days ago».
pub(super) fn ago(ms: i64) -> String {
    let min = ms.max(0) / 60_000;
    match min {
        0 => "just now".into(),
        1..=59 => format!("{min} min ago"),
        60..=1439 => format!("{} h ago", min / 60),
        _ => format!("{} days ago", min / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::Provider;

    fn info(id: u64, role: Role, parent: Option<u64>, state: State, updated: i64) -> SessionInfo {
        SessionInfo { goal: None, talk: false,
            remote: None,
            account: None,
            id,
            provider: Provider::CLAUDE,
            cwd: "/home/u/projects".into(),
            model: None,
            autonomy: Default::default(),
            effort: None,
            profile: None,
            title: format!("чат {id}"),
            state,
            agent_session: None,
            created: 0,
            updated,
            plan: None,
            role,
            parent,
            voice_of: None,
            project: None,
            rest: false,
            repeat: None,
            resume_at: None,
            queued: Vec::new(),
            queue_held: false, judging: 0,
            snoozed: None, person_at: None,
            legs: Vec::new(),
            handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        }
    }

    #[test]
    fn the_users_recent_and_busy_chats_the_latest_first() {
        let h = 3600 * 1000;
        let now = 100 * h;
        let mut local = info(102, Role::Chat, None, State::Idle, now - 2 * h);
        local.profile = Some("Local agent".into());
        local.title.clear();
        let list = [
            info(84, Role::Dispatcher, None, State::Idle, now),
            info(91, Role::Chat, Some(84), State::Working, now),
            local,
            info(7, Role::Chat, None, State::Asleep, now - 99 * h),
            info(8, Role::Chat, None, State::Working, 0),
        ];
        let all = said(&list, Some(84), now, true).unwrap();
        assert!(all.contains("\n7 «чат 7»") && !all.contains("left out"), "the old one too: {all}");
        let said = said(&list, Some(84), now, false).unwrap();
        let lines: Vec<&str> = said.lines().skip(1).collect();
        assert_eq!(
            lines,
            [
                "102 (its words stay on that server) — idle (its turn is over), on «Local agent» (the user's own model server), in /home/u/projects, changed 2 h ago",
                "8 «чат 8» — working, on the Claude subscription, in /home/u/projects, changed 4 days ago",
            ],
            "not itself or its tasks; an old idle chat is left out, a busy one is not"
        );
        assert!(said.contains("chat_status reads one whole") && said.contains("close_chat"), "{said}");
        assert!(said.contains("tasks with all lists them too"), "{said}");
        assert_eq!(super::said(&list[..2], Some(84), now, true), None);
    }
}
