// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Доска проекта» in the window ([`nova_brain::board`]): its presses and
//! the sidebar's ways out of it, the caret placed in a field, the keys
//! (Tab between the fields, Enter and ⌘Enter to save, Esc back out — the
//! innermost first: the question, the panel, the goal, the page), pastes,
//! a drag in the note's lines, and what its controls are to a screen
//! reader or an agent.

use super::{clip::Place, BrainWindow};
use crate::ui::board_page::BoardAct;
use crate::ui::{BrainAction, ProjectAction};
use nova_app::access::{Act, Role, Spec};
use nova_app::{Cx, KeyEvent};
use nova_brain::board::{Field, Kind};
use nova_brain::words::board as w;
use nova_brain::{BrainApp, Draft, Key};

impl BrainWindow {
    /// A press on the page, or one that leaves it (a chat, a new chat,
    /// another page). True when `action` was the page's alone.
    pub(super) fn board_act(&mut self, action: &BrainAction, pos: (f32, f32), clicks: u32, extend: bool) -> bool {
        let app = &mut self.app;
        let a = match action {
            BrainAction::Board(a) => a,
            // A project's menu opens over the page; what it then does leaves it.
            BrainAction::Project(ProjectAction::Menu(_) | ProjectAction::Head(_) | ProjectAction::Popup | ProjectAction::ClosePopup) => return false,
            BrainAction::Select(_) | BrainAction::NewChat | BrainAction::Profiles | BrainAction::Project(_) | BrainAction::Dispatcher
                | BrainAction::Kit(_) | BrainAction::Reclaim(_)
                if app.board().open =>
            {
                app.close_board();
                return false;
            }
            _ => return false,
        };
        match a {
            BoardAct::Show(id) => {
                app.projects.popup = None;
                app.search = None;
                app.open_board(id);
            }
            BoardAct::Dispatcher => {
                let project = app.board().project.clone();
                app.close_board();
                app.open_project_dispatcher(&project);
            }
            BoardAct::EditGoal => app.board_edit_goal(),
            BoardAct::SaveGoal => app.board_save_goal(),
            BoardAct::CancelGoal => app.board_cancel_goal(),
            BoardAct::Pick(id) => app.board_pick(id),
            BoardAct::NewWork => app.board_new_work(),
            BoardAct::ClosePanel => app.board_close_panel(),
            BoardAct::SaveWork => app.board_save_work(),
            BoardAct::After(id) => app.board_toggle_after(id),
            BoardAct::DropAsk => app.board_drop_ask(),
            BoardAct::Drop => app.board_drop(),
            BoardAct::DropCancel => app.board_drop_cancel(),
            BoardAct::OpenTask(id) => {
                app.close_board();
                app.show_chat(*id);
            }
            BoardAct::Ended => app.board_toggle_ended(),
            BoardAct::Kind(kind) => app.board_kind(*kind),
            BoardAct::For(work) => app.board_for(work.as_deref()),
            BoardAct::Write => app.board_write_note(),
            BoardAct::Remove(id) => app.board_remove_ask(*id),
            BoardAct::RemoveYes => app.board_remove(),
            BoardAct::RemoveNo => app.board_remove_cancel(),
            BoardAct::Page => {}
            BoardAct::Field(field) => self.board_press(*field, pos, clicks, extend),
        }
        true
    }

    /// A press in `field`: it takes the keys, the caret goes where pressed.
    fn board_press(&mut self, field: Field, pos: (f32, f32), clicks: u32, extend: bool) {
        let page = self.app.board_mut();
        page.focus = Some(field);
        let Some(draft) = page.draft_mut(field) else { return };
        if field == Field::Note {
            return self.form.board.press(draft, pos, clicks, extend);
        }
        if let Some(at) = self.form.at(field, pos.0) {
            match clicks {
                1 => draft.place(at, extend),
                2 => draft.select(nova_edit::word_at(draft.text(), at)),
                _ => draft.select_all(),
            }
        }
    }

    /// The pointer moved with a press held in the note: it selects.
    pub(super) fn board_drag(&mut self, pos: (f32, f32)) -> bool {
        let page = self.app.board_mut();
        page.open && page.focus == Some(Field::Note) && self.form.board.drag_to(&mut page.note.text, pos)
    }

    /// A key while the page is open; it takes every key.
    pub(super) fn board_key(&mut self, cx: &mut Cx, k: &KeyEvent) -> bool {
        if k.key == nova_app::Key::Tab {
            self.app.board_tab();
        } else if let Some((key, mods)) = nova_app::edit_key(k) {
            let layout = self.form.board.layout(&self.app.board().note.text);
            let (typed, effect) = self.app.board_key(key, mods, &layout);
            self.clip(cx, Place::Board, effect);
            if !typed {
                match key {
                    Key::Escape => self.board_back(),
                    Key::Enter => self.board_enter(),
                    _ => {}
                }
            }
        }
        cx.redraw();
        true
    }

    /// Esc: the innermost thing open goes, the page last.
    fn board_back(&mut self) {
        let app = &mut self.app;
        let page = app.board();
        if page.removing.is_some() {
            app.board_remove_cancel();
        } else if page.panel.as_ref().is_some_and(|p| p.dropping.is_some()) {
            app.board_drop_cancel();
        } else if page.panel.is_some() {
            app.board_close_panel();
        } else if page.goal.is_some() {
            app.board_cancel_goal();
        } else if page.focus.is_some() {
            app.board_mut().focus = None;
        } else {
            app.close_board();
        }
    }

    /// Enter in a one-line field, ⌘Enter in the note: what that field is for is saved.
    fn board_enter(&mut self) {
        let app = &mut self.app;
        match app.board().focus {
            Some(Field::Goal) => app.board_save_goal(),
            Some(Field::Title | Field::Why | Field::Done | Field::Owns) => app.board_save_work(),
            Some(Field::DropWhy) => app.board_drop(),
            Some(Field::Removal) => app.board_remove(),
            Some(Field::Note) => app.board_write_note(),
            None => {}
        }
    }

    /// Focus and text for the page's fields, from a screen reader or an agent.
    pub(super) fn board_access_do(&mut self, cx: &mut Cx, a: &BoardAct, act: &Act) -> bool {
        let BoardAct::Field(field) = a else { return false };
        let page = self.app.board_mut();
        match act {
            Act::Focus => page.focus = Some(*field),
            Act::SetValue(text) => {
                page.focus = Some(*field);
                let Some(draft) = page.draft_mut(*field) else { return false };
                *draft = Draft::new(text);
            }
            _ => return false,
        }
        cx.redraw();
        true
    }
}

/// What a control of the page is to a person; `None` for what takes only the pointer.
pub(super) fn spec(app: &BrainApp, a: &BoardAct) -> Option<Spec> {
    use Role::*;
    let page = app.board();
    let name = |id: &str| page.view.as_ref().and_then(|v| v.works.iter().find(|w| w.item.id == id)).map_or_else(|| id.to_string(),
        |w| format!("{} · {}", w.item.id, w.item.title));
    Some(match a {
        BoardAct::Show(id) if app.projects.popup.is_some() => Spec::called(MenuItem, w::title()).value(id.clone()),
        BoardAct::Show(id) => Spec::called(ListItem, w::title()).selected(page.open && page.project == *id).value(app.board_tally(id).unwrap_or_default()),
        BoardAct::Dispatcher => Spec::called(Button, w::to_dispatcher()),
        BoardAct::EditGoal => Spec::called(Button, w::edit_goal()).value(page.view.as_ref().map(|v| v.goal.clone()).unwrap_or_default()),
        BoardAct::SaveGoal => Spec::named(Button, w::save()).disabled(page.busy()),
        BoardAct::CancelGoal | BoardAct::RemoveNo | BoardAct::DropCancel => Spec::named(Button, w::cancel()),
        BoardAct::Pick(id) => {
            let said = app.board_lines().into_iter().find(|l| l.work.item.id == *id).map(|l| l.said).unwrap_or_default();
            Spec::called(ListItem, name(id)).value(said).selected(page.panel.as_ref().is_some_and(|p| p.work.as_deref() == Some(id.as_str())))
        }
        BoardAct::NewWork => Spec::called(Button, w::add_work()),
        BoardAct::ClosePanel if page.panel.as_ref().is_some_and(|p| p.work.is_some()) => Spec::named(Button, w::close()),
        BoardAct::ClosePanel => Spec::named(Button, w::cancel()),
        BoardAct::SaveWork => Spec::named(Button, w::save()).disabled(page.busy()),
        BoardAct::After(id) => Spec::called(Toggle, format!("{}: {}", w::after(), name(id))).checked(page.panel.as_ref().is_some_and(|p| p.after.contains(id))),
        BoardAct::DropAsk => Spec::called(Button, w::drop_work()),
        BoardAct::Drop => Spec::called(Button, w::drop_yes()).disabled(page.busy()),
        BoardAct::OpenTask(_) => Spec::named(Button, w::open_task()),
        BoardAct::Ended => Spec::named(Button, w::hide_ended()).checked(page.ended),
        BoardAct::Kind(kind) => {
            let label = match kind {
                Kind::Contract => w::contract(),
                Kind::Finding => w::finding(),
                Kind::Decision | Kind::Unknown => w::decision(),
            };
            Spec::called(Radio, format!("{}: {label}", w::it_is())).checked(page.note.kind == *kind)
        }
        BoardAct::For(None) => Spec::called(Toggle, format!("{} {}", w::for_works(), w::for_all())).checked(page.note.for_items.is_empty()),
        BoardAct::For(Some(id)) => Spec::called(Toggle, format!("{} {}", w::for_works(), name(id))).checked(page.note.for_items.contains(id)),
        BoardAct::Write => Spec::called(Button, w::write()).disabled(page.busy() || page.note.text.is_blank()),
        BoardAct::Remove(id) => {
            let told = page.view.as_ref().and_then(|v| v.notes.iter().find(|n| n.note.id == *id));
            Spec::called(Button,
                w::remove_note(&told.map(|t| app.board_author(t)).unwrap_or_default())).value(told.map(|t| t.note.text.clone()).unwrap_or_default())
        }
        BoardAct::RemoveYes => Spec::called(Button, w::remove()).disabled(page.busy()),
        BoardAct::Field(f) => {
            let label = match f {
                Field::Goal => w::goal_label(),
                Field::Title => w::work_title(),
                Field::Why => w::work_why(),
                Field::Done => w::work_done(),
                Field::Owns => w::work_owns(),
                Field::DropWhy => w::why_drop(),
                Field::Note => w::notes(),
                Field::Removal => w::why_remove(),
            };
            let text = page.draft(*f).map(|d| d.text().to_string()).unwrap_or_default();
            Spec::called(TextField, label).value(text).focused(page.focus == Some(*f))
        }
        BoardAct::Page => return None,
    })
}
