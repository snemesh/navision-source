// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A chat's menu and name in the window (`ui::chat_menu`): its items, the
//! name's field with the keys while it is open — Enter keeps the name, Esc
//! leaves the old one, a press anywhere else keeps what is typed — and
//! Ctrl+Tab (Ctrl+Shift+Tab back) to the next chat of the sidebar.

use super::{clip::Place, BrainWindow};
use crate::ui::chat_menu::ChatAct;
use crate::ui::BrainAction;
use nova_app::{Cx, Key, KeyEvent};
use nova_brain::markdown::Link;
use nova_brain::project::Popup;

impl BrainWindow {
    /// A press of the chat's menu or name: true when it was one.
    pub(super) fn chat_act(&mut self, cx: &mut Cx, action: &BrainAction) -> bool {
        let BrainAction::Chat(act) = action else { return false };
        if !matches!(act, ChatAct::Field) {
            self.app.projects.popup = None;
        }
        match act {
            ChatAct::Menu(id) => {
                // The editors it offers are looked for once, off this thread.
                self.app.want_ides();
                // Under the name, from its left edge.
                let at = self.hits.iter().rev().find(|h| h.action == *action).map(|h| (h.rect.x, h.rect.y + h.rect.h + 4.0));
                self.app.projects.popup = at.map(|at| Popup::Chat { id: *id, at });
            }
            ChatAct::Rename(id) => self.app.rename_start(*id),
            ChatAct::Folder(id) => {
                if let Some(cwd) = self.app.sessions.iter().find(|s| s.id == *id).map(|s| s.cwd.clone()) {
                    self.open_link(&Link::Path { path: cwd, line: None });
                }
            }
            ChatAct::CopyTitle(id) => {
                if let Some(title) = self.app.sessions.iter().find(|s| s.id == *id).map(|s| s.title.clone()) {
                    cx.copy(title);
                }
            }
            ChatAct::CopyPath(id) => {
                if let Some(cwd) = self.app.sessions.iter().find(|s| s.id == *id).map(|s| s.cwd.clone()) {
                    cx.copy(cwd);
                }
            }
            ChatAct::Beside(id) => self.app.open_beside(*id),
            ChatAct::Review(id) => self.app.review_chat(*id),
            ChatAct::CloseCheck(id) => self.app.close_check(*id),
            ChatAct::Close(id) => self.archive_ask(*id, &BrainAction::Chat(ChatAct::Close(*id))),
            ChatAct::Ide(id, i) => {
                let ide = self.app.changes.files.ides().get(*i).map(|ide| ide.program.clone());
                if let (Some(program), Some(cwd)) = (ide, self.app.sessions.iter().find(|s| s.id == *id).map(|s| s.cwd.clone())) {
                    cx.launch(vec![program.into_os_string(), cwd.into()]);
                }
            }
            ChatAct::Edit(path) => self.open_link(&Link::Path { path: path.clone(), line: Some(1) }),
            ChatAct::Field => {}
        }
        true
    }

    /// A press on `action` while a name is typed: anything but its field
    /// keeps the name typed.
    pub(super) fn rename_blur(&mut self, action: &BrainAction) {
        if self.app.renaming().is_some() && !matches!(action, BrainAction::Chat(ChatAct::Field)) {
            self.app.rename_save();
        }
    }

    /// A key while a name is typed: true when it took it.
    pub(super) fn rename_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        if self.app.renaming().is_none() {
            return false;
        }
        match nova_app::edit_key(k) {
            None => return true,
            Some((nova_brain::Key::Enter, _)) => self.app.rename_save(),
            Some((nova_brain::Key::Escape, _)) => self.app.rename_cancel(),
            Some((key, mods)) => {
                let effect = self.app.rename_key(key, mods);
                self.clip(cx, Place::Rename, effect);
            }
        }
        cx.redraw();
        true
    }

    /// Pasted text while a name is typed: true when it took it.
    pub(super) fn rename_paste(&mut self, text: &str) -> bool {
        if self.app.renaming().is_none() {
            return false;
        }
        self.app.rename_paste(text);
        true
    }

    /// Ctrl+Tab and Ctrl+Shift+Tab: the next chat, or the one before.
    pub(super) fn step_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        if k.key != Key::Tab || !k.mods.ctrl || k.mods.alt || k.mods.logo {
            return false;
        }
        self.app.rename_save();
        self.app.step_chat(&crate::ui::clock(), k.mods.shift);
        cx.redraw();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{click_on, draw, key, window};
    use super::super::Launch;
    use crate::ui::chat_menu::ChatAct;
    use crate::ui::BrainAction;
    use nova_app::Key;
    use nova_brain::project::Popup;
    use nova_brain::{Autonomy, Provider, Role, SessionInfo, State};

    fn chat(id: u64, title: &str, updated: i64) -> SessionInfo {
        SessionInfo { goal: None, talk: false, remote: None, account: None, id, provider: Provider::CLAUDE, cwd: "/home/u/site".into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: title.into(), state: State::Idle, agent_session: None, created: updated, updated, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }
    }

    #[test]
    fn the_headers_name_opens_the_chats_menu_and_renames_it_in_place() {
        let (mut w, f) = window("chat-menu", &Launch::default());
        w.app.sessions = vec![chat(1, "Сайт", 20), chat(2, "Диски", 10)];
        w.app.show_chat(1);
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Chat(ChatAct::Menu(1)));
        assert!(matches!(w.app.projects.popup, Some(Popup::Chat { id: 1, .. })), "the name and ⌄ open its menu");
        key(&mut w, Key::Other, false);
        assert!(matches!(w.app.projects.popup, Some(Popup::Chat { id: 1, .. })), "Shift or ⊞ alone, on its way to ⇧⊞4: the menu stays for the screenshot");
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Chat(ChatAct::Rename(1)));
        assert!(w.app.projects.popup.is_none() && w.app.renaming().is_some(), "the menu goes, the name is a field");
        draw(&mut w, &f);
        assert!(w.hits.iter().any(|h| h.action == BrainAction::Chat(ChatAct::Field)), "the field in the header");
        for c in "Блог".chars() {
            key(&mut w, Key::Char(c), false);
        }
        assert!(w.app.composer.draft.text().is_empty(), "the letters are the name's, not the message's");
        key(&mut w, Key::Enter, false);
        assert_eq!((w.app.sessions[0].title.as_str(), w.app.renaming().is_none()), ("Блог", true));
        key(&mut w, Key::Tab, true);
        assert_eq!(w.app.current, Some(2), "Ctrl+Tab: the next chat");
        key(&mut w, Key::Tab, true);
        assert_eq!(w.app.current, Some(1), "round to the first");
    }
}
