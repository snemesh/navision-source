// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Переименовать» a chat, as Claude Code's: its name in the header turns
//! into a field with the name selected, Enter keeps what is typed, Esc
//! leaves the old one. The service keeps the name ([`Request::Rename`]),
//! and a name its model was still making for the chat is not taken after.
//! The list shows the new name at once, before the service's next list.

use crate::{io::Req, BrainApp, Draft, Effect, Key, Lines, Mods};
use nova_agent::wire::{Request, Role};
use nova_edit::Clip;

/// The chat whose name is being typed, and what is typed.
#[derive(Debug)]
pub struct Renaming {
    pub id: u64,
    pub draft: Draft,
}

impl BrainApp {
    /// «Переименовать» chat `id`: it is shown, its name in a field. The
    /// dispatcher keeps its own name.
    pub fn rename_start(&mut self, id: u64) {
        let Some(s) = self.sessions.iter().find(|s| s.id == id) else { return };
        if s.role == Role::Dispatcher {
            return;
        }
        let mut draft = Draft::default();
        draft.type_text(&crate::title::shown(&s.title));
        draft.select_all();
        self.show_chat(id);
        self.sidebar.renaming = Some(Renaming { id, draft });
    }

    /// The chat's name being typed, if it is the one shown.
    pub fn renaming(&self) -> Option<&Renaming> {
        self.sidebar.renaming.as_ref().filter(|r| Some(r.id) == self.current)
    }

    /// Enter: the name typed is the chat's; an empty one changes nothing.
    pub fn rename_save(&mut self) {
        let Some(r) = self.sidebar.renaming.take() else { return };
        let title: String = r.draft.text().split_whitespace().collect::<Vec<_>>().join(" ");
        let Some(s) = self.sessions.iter_mut().find(|s| s.id == r.id) else { return };
        if title.is_empty() || crate::title::shown(&s.title) == title {
            return;
        }
        s.title = title.clone();
        self.ask(Req::Plain(Request::Rename { id: r.id, title }));
    }

    /// Esc, or a press elsewhere: the name stays as it was.
    pub fn rename_cancel(&mut self) {
        self.sidebar.renaming = None;
    }

    /// A key in the name's field: letters go in, the edit keys edit.
    pub fn rename_key(&mut self, key: Key, mods: Mods) -> Option<Effect> {
        let draft = &mut self.sidebar.renaming.as_mut()?.draft;
        match key {
            Key::Char(c) if !mods.cmd => {
                draft.type_text(c.encode_utf8(&mut [0; 4]));
                None
            }
            _ => edit(draft, key, mods),
        }
    }

    /// Text pasted or dictated into the name's field: one line.
    pub fn rename_paste(&mut self, text: &str) {
        if let Some(r) = self.sidebar.renaming.as_mut() {
            r.draft.paste(&text.replace(['\n', '\r', '\t'], " "));
        }
    }

    /// Ctrl+Tab: the chat after the one shown in the sidebar's order
    /// (`back`, Ctrl+Shift+Tab: the one before), round from the end to
    /// the start; the folded and hidden ones are passed over.
    pub fn step_chat(&mut self, clock: &crate::tree::Clock, back: bool) {
        let row = |l| if let crate::tree::Side::Row(r) = l { Some(self.sessions[r.index].id) } else { None };
        let ids: Vec<u64> = self.side(clock).into_iter().filter_map(row).collect();
        if ids.is_empty() {
            return;
        }
        let at = self.current.and_then(|c| ids.iter().position(|i| *i == c));
        let next = match (at, back) {
            (None, false) => 0,
            (None, true) => ids.len() - 1,
            (Some(i), false) => (i + 1) % ids.len(),
            (Some(i), true) => (i + ids.len() - 1) % ids.len(),
        };
        if Some(ids[next]) != self.current {
            self.show_chat(ids[next]);
            // The chat it went to is shown, not switched to under a page that covers it.
            if self.current == Some(ids[next]) {
                self.close_tasks_page();
                self.close_board();
                self.close_reclaim();
                self.close_kit();
            }
        }
    }
}

/// An edit key in a one-line field of the window (a name, a time): what
/// it does to `draft`, and what the window does then.
pub(crate) fn edit(draft: &mut Draft, key: Key, mods: Mods) -> Option<Effect> {
    let command = nova_edit::command(key, mods)?;
    let lines = Lines::plain(draft.text());
    draft.apply(&command, &lines).map(|clip| match clip {
        Clip::Copy(text) => Effect::Copy(text),
        Clip::Paste => Effect::Paste,
    })
}

#[cfg(test)]
mod tests {
    use crate::{Autonomy, BrainApp, NewChat, Provider};
    use nova_agent::wire::{Role, SessionInfo, State};

    fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        BrainApp::new("/nonexistent/nova-brain-rename-test.sock".into(), chat, std::sync::Arc::new(|| {}))
    }

    fn chat(id: u64, title: &str, updated: i64) -> SessionInfo {
        SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: "/home/u/site".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: title.into(), state: State::Idle, agent_session: None, created: updated, updated, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }
    }

    #[test]
    fn a_chat_renamed_shows_its_new_name_at_once() {
        let mut a = app();
        a.sessions = vec![chat(1, "Э-э, скажи, сколько диска", 10)];
        a.rename_start(1);
        assert_eq!(a.current, Some(1), "the chat renamed is shown");
        let r = a.renaming().expect("its name in a field");
        assert_eq!(r.draft.text(), "Сколько диска", "the name as the header shows it");
        a.rename_key(crate::Key::Char('Д'), crate::Mods::default());
        a.rename_paste("иски\n дома");
        a.rename_save();
        assert!(a.renaming().is_none());
        assert_eq!(a.sessions[0].title, "Диски дома", "the selection was replaced; the paste is one line");
        a.rename_start(1);
        a.rename_key(crate::Key::Backspace, crate::Mods::default());
        a.rename_save();
        assert_eq!(a.sessions[0].title, "Диски дома", "an empty name changes nothing");
        a.sessions.push(SessionInfo { role: Role::Dispatcher, ..chat(2, "", 5) });
        a.rename_start(2);
        assert!(a.renaming().is_none(), "the dispatcher keeps its name");
    }

    #[test]
    fn ctrl_tab_goes_round_the_chats_in_the_sidebars_order() {
        let mut a = app();
        a.sessions = vec![chat(1, "a", 30), chat(2, "b", 20), chat(3, "c", 10)];
        let clock = crate::tree::Clock { now_ms: 40, offset_s: 0 };
        let order: Vec<u64> = a.side(&clock).into_iter().filter_map(|l| if let crate::tree::Side::Row(r) = l { Some(a.sessions[r.index].id) } else { None }).collect();
        a.step_chat(&clock, false);
        assert_eq!(a.current, Some(order[0]), "none shown: the first");
        a.step_chat(&clock, false);
        assert_eq!(a.current, Some(order[1]));
        a.step_chat(&clock, true);
        a.step_chat(&clock, true);
        assert_eq!(a.current, Some(order[2]), "back from the first: the last");
    }
}
