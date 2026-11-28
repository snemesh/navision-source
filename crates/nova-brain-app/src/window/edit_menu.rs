// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A right click on text in the window: the menu of `ui::edit_menu` at the
//! pointer, with the place under it given the keys first, as on macOS —
//! a right click in a field focuses it, one on a word of the transcript
//! selects the word (what is selected already stays). Its rows go through
//! the keys (`keys`): «Копировать» is ⌘C there, so the menu and the keys
//! never differ. Words that are no text place — a chat's name in the
//! header, a step's line, a card, a button — are copied as drawn.

use super::{BrainWindow, Focus};
use crate::ui::edit_menu::EditAct;
use crate::ui::{BrainAction, ProjectAction};
use nova_app::{Cx, KeyEvent, Mods, Prim, RectF};
use nova_brain::project::Popup;

impl BrainWindow {
    /// A right press at `pos`: the menu for the text there; false when
    /// there is none (a bare part of the window).
    pub(super) fn edit_menu_at(&mut self, pos: (f32, f32)) -> bool {
        // An open menu's backdrop and card are no text: the place under them is.
        let menu = |a: &BrainAction| matches!(a, BrainAction::Project(ProjectAction::ClosePopup | ProjectAction::Popup));
        let Some(action) = super::all_under(&self.hits, pos).find(|h| !menu(&h.action)).map(|h| h.action.clone()) else { return false };
        self.edit_words = None;
        let field = match action {
            BrainAction::Composer => {
                self.focus = Focus::Draft;
                self.selection.clear();
                true
            }
            BrainAction::Search if self.app.search.is_some() => {
                self.focus_search();
                true
            }
            BrainAction::Transcript | BrainAction::Said(_) | BrainAction::OpenLink(_) | BrainAction::Plan
            | BrainAction::RunMark(_) | BrainAction::Output(..) => {
                self.focus = Focus::Transcript;
                self.app.composer.draft.deselect();
                // The word under the pointer, unless something is selected.
                if self.selection.text().is_none() {
                    self.selection.press(pos, 2);
                }
                false
            }
            _ => {
                let words = self.words_at(pos);
                if words.is_empty() {
                    return false;
                }
                self.edit_words = Some(words);
                false
            }
        };
        self.app.projects.popup = Some(Popup::Edit { at: pos, field });
        true
    }

    /// A press of the menu: true when it was one. Its rows are the keys'.
    pub(super) fn edit_act(&mut self, cx: &mut Cx, action: &BrainAction) -> bool {
        let BrainAction::Edit(act) = *action else { return false };
        self.app.projects.popup = None;
        if let Some(words) = self.edit_words.take() {
            if act == EditAct::Copy {
                cx.copy(words);
                return true;
            }
        }
        let c = match act {
            EditAct::Cut => 'x',
            EditAct::Copy => 'c',
            EditAct::Paste => 'v',
            EditAct::SelectAll => 'a',
        };
        let k = KeyEvent { key: nova_app::Key::Char(c), mods: Mods { ctrl: true, ..Mods::default() }, text: None, repeat: false };
        self.key(cx, &k);
        true
    }

    /// The words drawn in what is under `pos`: a line told to screen
    /// readers whole, else the words inside the control there.
    fn words_at(&self, pos: (f32, f32)) -> String {
        let inside = |r: &RectF| r.contains(pos);
        if let Some(said) = self.said.iter().find(|s| inside(&s.rect)) {
            return said.text.clone();
        }
        // The sidebar's backdrop holds every row: only a control's own words.
        let hit = super::all_under(&self.hits, pos).find(|h| !matches!(h.action, BrainAction::Sidebar | BrainAction::ResizeSidebar | BrainAction::Project(_)));
        hit.map(|h| nova_app::access::words_in(&self.drawn_words, h.rect)).unwrap_or_default()
    }

    /// Keep the words of a frame drawn, for [`Self::words_at`].
    pub(super) fn keep_words(&mut self, prims: &[Prim]) {
        self.drawn_words.clear();
        self.drawn_words.extend(prims.iter().filter(|p| matches!(p, Prim::Text { .. })).cloned());
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::chat_menu::ChatAct;
    use crate::ui::edit_menu::EditAct;
    use crate::ui::BrainAction;
    use crate::window::tests::{answer, click, draw, spot, text_at};
    use nova_app::{App, Button, Cx, Event, Request};
    use nova_brain::project::Popup;

    fn right_click(w: &mut crate::window::BrainWindow, pos: (f32, f32)) {
        w.event(&mut Cx::default(), Event::Press { pos, button: Button::Right, clicks: 1, mods: Default::default() });
    }

    fn copied(cx: &Cx) -> Option<&str> {
        cx.requests().iter().find_map(|r| if let Request::Copy(t) = r { Some(t.as_str()) } else { None })
    }

    /// A right click on a word of an answer: «Копировать» copies the word,
    /// as ⌘C after a double click does (#1285).
    #[test]
    fn a_right_click_on_a_word_copies_it() {
        let (mut w, f, prims) = answer("edit-word", "Это Remote Navision сервер.");
        let ((x, y), size) = text_at(&prims, "Это Remote Navision сервер.");
        right_click(&mut w, (x + 6.0 * size * 0.55, y + size / 2.0));
        assert!(matches!(w.app.projects.popup, Some(Popup::Edit { field: false, .. })), "the menu over the transcript");
        draw(&mut w, &f);
        let at = spot(&w, &BrainAction::Edit(EditAct::Copy));
        let cx = click(&mut w, at);
        assert_eq!(copied(&cx), Some("Remote"));
        assert!(w.app.projects.popup.is_none(), "the menu is done");
    }

    /// The draft's menu cuts, and pastes back to the draft.
    #[test]
    fn the_drafts_menu_cuts_and_pastes() {
        let (mut w, f, _) = answer("edit-draft", "Ответ.");
        w.app.composer.draft = nova_brain::Draft::new("черновик");
        draw(&mut w, &f);
        let at = spot(&w, &BrainAction::Composer);
        right_click(&mut w, at);
        assert!(matches!(w.app.projects.popup, Some(Popup::Edit { field: true, .. })));
        draw(&mut w, &f);
        let at = spot(&w, &BrainAction::Edit(EditAct::SelectAll));
        click(&mut w, at);
        draw(&mut w, &f);
        let at = spot(&w, &BrainAction::Composer);
        right_click(&mut w, at);
        draw(&mut w, &f);
        let at = spot(&w, &BrainAction::Edit(EditAct::Cut));
        let cx = click(&mut w, at);
        assert_eq!(copied(&cx), Some("черновик"));
        assert_eq!(w.app.composer.draft.text(), "");
        draw(&mut w, &f);
        let at = spot(&w, &BrainAction::Composer);
        right_click(&mut w, at);
        draw(&mut w, &f);
        let at = spot(&w, &BrainAction::Edit(EditAct::Paste));
        let cx = click(&mut w, at);
        assert_eq!(cx.requests(), [Request::PasteAny]);
        w.event(&mut Cx::default(), Event::Paste("назад".into()));
        assert_eq!(w.app.composer.draft.text(), "назад");
    }

    /// The chat's name in the header has no text field: «Копировать»
    /// copies the words drawn there, and its menu «Скопировать название».
    #[test]
    fn the_chats_name_is_copied_as_drawn_and_from_its_menu() {
        let (mut w, f, _) = answer("edit-title", "Ответ.");
        use nova_agent::wire::{Role, SessionInfo, State};
        w.app.sessions = vec![SessionInfo { goal: None, talk: false, remote: None, account: None, id: 1, provider: nova_agent::Provider::CLAUDE, cwd: "/home/u".into(), model: None, autonomy: nova_agent::Autonomy::Ask, effort: None, profile: None, title: "Remote Navision".into(), state: State::Idle, agent_session: None, created: 0, updated: 1, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false }];
        draw(&mut w, &f);
        let name = spot(&w, &BrainAction::Chat(ChatAct::Menu(1)));
        right_click(&mut w, name);
        assert!(matches!(w.app.projects.popup, Some(Popup::Edit { field: false, .. })));
        draw(&mut w, &f);
        let at = spot(&w, &BrainAction::Edit(EditAct::Copy));
        let cx = click(&mut w, at);
        assert_eq!(copied(&cx), Some("Remote Navision"));
        draw(&mut w, &f);
        click(&mut w, name);
        draw(&mut w, &f);
        let at = spot(&w, &BrainAction::Chat(ChatAct::CopyTitle(1)));
        let cx = click(&mut w, at);
        assert_eq!(copied(&cx), Some("Remote Navision"));
    }
}
