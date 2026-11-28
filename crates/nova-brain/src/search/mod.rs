// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sidebar's search: ⌘K opens a field over the sessions, the typed
//! words keep the sessions whose title or folder has them
//! ([`crate::tree::side_list`]) and, once the service has looked, those
//! whose conversation has them (`Request::Find`), ↑ ↓ choose among them,
//! ⏎ shows the chosen one and Esc closes the search. While it is open the
//! keys are its. The closed chats that have them stand after the open
//! ones ([`archived`]).

mod archived;

use crate::io::Req;
use crate::tree::{side_found, Clock, Side};
use crate::{BrainApp, Draft, Effect, Key, Lines, Mods};

/// The open search: what is typed and which of the found is chosen.
#[derive(Debug, Default)]
pub struct Search {
    pub field: Draft,
    pub chosen: usize,
    /// The sessions whose conversation has the text, and that text.
    said: (String, Vec<u64>),
    /// The closed sessions, as the service gave them when the search opened.
    archive: Vec<crate::SessionInfo>,
}

impl Search {
    /// A search with `text` typed.
    pub fn with(text: &str) -> Search {
        Search { field: Draft::new(text), ..Search::default() }
    }

    /// The sessions whose conversation has what is typed now (none until
    /// the service answered for this very text).
    fn said(&self) -> &[u64] {
        if self.said.0 == self.field.text().trim() {
            &self.said.1
        } else {
            &[]
        }
    }
}

impl BrainApp {
    /// ⌘K: open the search, or close it if it is open.
    pub fn toggle_search(&mut self) {
        match self.search {
            Some(_) => self.search = None,
            None => {
                self.search = Some(Search::default());
                self.ask(Req::Archive);
            }
        }
    }

    /// What the search keeps (everything while it is closed).
    pub fn search_query(&self) -> &str {
        self.search.as_ref().map_or("", |s| s.field.text())
    }

    /// The sidebar's lines as of `clock`, the search applied; without a
    /// query, the folded rows left out and the groups as the user arranged
    /// them.
    pub fn side(&self, clock: &Clock) -> Vec<Side> {
        let said = self.search.as_ref().map_or(&[][..], Search::said);
        let lines = side_found(&self.sessions, clock, self.search_query(), said, self.grouping.as_ref());
        let lines = crate::history::with_pasts(lines, self, clock);
        let mut lines = crate::cloud::with_clouds(lines, &self.cloud, self.search_query());
        if let Some(s) = &self.search {
            lines = s.with_archived(lines, &self.search_query().trim().to_lowercase(), self.grouping.as_ref(), clock);
        }
        if self.search_query().trim().is_empty() {
            let lines = self.sidebar.folds.apply(lines, |r| self.sessions[r.index].id);
            let open = self.sidebar.folds.is_folded(&crate::tree::Fold::Hidden);
            self.sidebar.arrange.apply(lines, open, |r| self.sessions[r.index].waits_for_user())
        } else {
            lines
        }
    }

    /// The session the search has chosen, if it is open and found any.
    pub fn search_chosen(&self, clock: &Clock) -> Option<u64> {
        let s = self.search.as_ref()?;
        let id = |l: Side| match l {
            Side::Row(r) => Some(self.sessions[r.index].id),
            Side::Archived(i) => s.archive.get(i).map(|a| a.id),
            _ => None,
        };
        let found: Vec<u64> = self.side(clock).into_iter().filter_map(id).collect();
        found.get(s.chosen.min(found.len().saturating_sub(1))).copied()
    }

    /// A key while the search is open: true when it took it (all but
    /// none), and what the window does with the clipboard — the field
    /// copies, cuts and pastes as every text field does. ⏎ shows the
    /// chosen session and closes the search.
    pub fn search_key(&mut self, key: Key, mods: Mods, clock: &Clock) -> (bool, Option<Effect>) {
        let Some(s) = self.search.as_mut() else { return (false, None) };
        let mut effect = None;
        match key {
            Key::Escape => self.search = None,
            Key::Up => s.chosen = s.chosen.saturating_sub(1),
            Key::Down => s.chosen += 1,
            Key::Enter => {
                match self.search_chosen(clock) {
                    Some(id) if !self.sessions.iter().any(|s| s.id == id) => self.show_archived(id),
                    Some(id) => {
                        // The chat found takes the place of «Задачи», as a press on it does.
                        self.close_tasks_page();
                        self.select(id);
                    }
                    None => {}
                }
                self.search = None;
            }
            Key::Char(c) if !mods.cmd => {
                s.field.type_text(c.encode_utf8(&mut [0; 4]));
                s.chosen = 0;
                self.find_said();
            }
            _ => {
                if let Some(command) = nova_edit::command(key, mods) {
                    let lines = Lines::plain(s.field.text());
                    effect = s.field.apply(&command, &lines).map(Effect::from);
                    s.chosen = 0;
                    self.find_said();
                }
            }
        }
        (true, effect)
    }

    /// Text pasted (or dictated) into the open search, at its caret.
    pub fn search_paste(&mut self, text: &str) {
        let Some(s) = self.search.as_mut() else { return };
        // One line: a pasted line break would end nothing here.
        s.field.type_text(&text.replace(['\r', '\n'], " "));
        s.chosen = 0;
        self.find_said();
    }

    /// The search, open with `text` typed (a screen reader or an agent set
    /// the field's value).
    pub fn set_search(&mut self, text: &str) {
        let archive = match self.search.take() {
            Some(s) => s.archive,
            None => {
                self.ask(Req::Archive);
                Vec::new()
            }
        };
        self.search = Some(Search { archive, ..Search::with(text) });
        self.find_said();
    }

    /// Ask the service which conversations have what is typed, when it is
    /// long enough to look for.
    fn find_said(&mut self) {
        let Some(s) = &self.search else { return };
        let text = s.field.text().trim().to_string();
        if text.chars().count() >= nova_agent::wire::FIND_MIN && s.said.0 != text {
            self.ask(Req::Find { text });
        }
    }

    /// The service found the conversations that have `text`.
    pub(crate) fn found(&mut self, text: String, ids: Vec<u64>) {
        if let Some(s) = self.search.as_mut() {
            s.said = (text, ids);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Autonomy, BrainApp, Key, Mods, NewChat, Provider, Role, SessionInfo, State};
    use crate::tree::Clock;

    #[test]
    fn typing_keeps_the_sessions_that_have_it_and_enter_shows_one() {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-search-test.sock".into(), chat, std::sync::Arc::new(|| {}));
        let info = |id, title: &str, cwd: &str| SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: cwd.into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: title.into(), state: State::Idle, agent_session: None, created: 0, updated: id as i64, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false };
        a.sessions = vec![info(1, "Установка Docker", "/home/u"), info(2, "Логи nginx", "/srv/web"), info(3, "Docker compose", "/srv/app")];
        let clock = Clock { now_ms: 10, offset_s: 0 };
        let none = Mods::default();
        assert!(!a.search_key(Key::Char('d'), none, &clock).0, "closed: the keys are the draft's");
        a.toggle_search();
        for c in "dock".chars() {
            a.search_key(Key::Char(c), none, &clock);
        }
        assert_eq!(a.search_chosen(&clock), Some(3), "the latest of the two first");
        a.search_key(Key::Down, none, &clock);
        a.search_key(Key::Down, none, &clock);
        assert_eq!(a.search_chosen(&clock), Some(1), "down stops at the last");
        a.search_key(Key::Backspace, none, &clock);
        assert_eq!(a.search_query(), "doc");
        for _ in 0..3 {
            a.search_key(Key::Backspace, none, &clock);
        }
        for c in "srv".chars() {
            a.search_key(Key::Char(c), none, &clock);
        }
        assert_eq!(a.search_chosen(&clock), Some(3), "the folder has it too");
        for _ in 0..3 {
            a.search_key(Key::Backspace, none, &clock);
        }
        for c in "rust".chars() {
            a.search_key(Key::Char(c), none, &clock);
        }
        assert_eq!(a.search_chosen(&clock), None, "no title or folder has it");
        a.found("rus".into(), vec![2]);
        assert_eq!(a.search_chosen(&clock), None, "an answer for older text is not this one's");
        a.found("rust".into(), vec![2]);
        assert_eq!(a.search_chosen(&clock), Some(2), "its conversation has it");
        for _ in 0..4 {
            a.search_key(Key::Backspace, none, &clock);
        }
        for c in "srv".chars() {
            a.search_key(Key::Char(c), none, &clock);
        }
        a.search_key(Key::Enter, none, &clock);
        assert_eq!((a.current, a.search.is_none()), (Some(3), true));
    }
}
