// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The project page in the window ([`nova_brain::project`]): its buttons,
//! fields and menus under the pointer, «Добавить папку…» through NovaOS's
//! file chooser, the keys and pastes while it is open, a right click on a
//! group in the sidebar (its menu), and the wheel over the page.

use crate::words::transcript as w;
use super::{clip::Place, BrainWindow, Focus};
use crate::ui::sidebar::arrange::GroupAction;
use crate::ui::{BrainAction, ProjectAction};
use nova_brain::tree::Fold;
use nova_app::{Cx, KeyEvent};
use nova_brain::project::{Field, Popup};
use nova_brain::Role;

impl BrainWindow {
    /// A press of the page or of a project's menu; `pos`, `clicks` and
    /// `extend` place the caret in a field. False when it is not theirs.
    pub(super) fn project_act(&mut self, action: &BrainAction, pos: (f32, f32), clicks: u32, extend: bool) -> bool {
        let BrainAction::Project(action) = action else { return false };
        let app = &mut self.app;
        // A press anywhere closes the menu open before it, but the one
        // that opens it again.
        if !matches!(action, ProjectAction::Open(..) | ProjectAction::Popup) {
            app.projects.popup = None;
        }
        match action {
            ProjectAction::New => {
                app.profiles.hide();
                let folder = app.current_info().map(|s| s.cwd.clone());
                app.new_project(folder.as_deref().filter(|f| *f != "/"));
            }
            ProjectAction::Edit(id) => {
                app.profiles.hide();
                app.edit_project(id);
            }
            ProjectAction::NewChat(id) => {
                app.projects.close();
                app.start_new_in(nova_brain::aim::Place::Project(id.clone()));
                self.focus = Focus::Draft;
            }
            ProjectAction::Dispatcher(id) => app.open_project_dispatcher(id),
            ProjectAction::Status(id) => {
                app.project_status(id);
                self.focus = Focus::Draft;
            }
            ProjectAction::Menu(id) => app.projects.popup = Some(Popup::Project { id: id.clone(), at: pos }),
            ProjectAction::Head(_) | ProjectAction::Page | ProjectAction::Popup | ProjectAction::ClosePopup => {}
            ProjectAction::Close => app.projects.close(),
            ProjectAction::Save => app.save_project(),
            ProjectAction::Delete => app.delete_project(),
            ProjectAction::Keep => app.projects.confirm = false,
            ProjectAction::AddFolder => self.choose_project_folder(),
            ProjectAction::RemoveFolder(i) => {
                if let Some(form) = app.projects.form.as_mut() {
                    form.remove_folder(*i);
                }
            }
            ProjectAction::Open(role, slot) => app.toggle_role_menu(*role, *slot),
            ProjectAction::Pick(role, value) => app.pick_role(*role, value.clone()),
            ProjectAction::RemovePushed => {
                if let Some(form) = app.projects.form.as_mut() {
                    form.toggle_remove_pushed();
                }
            }
            ProjectAction::Field(field) => {
                let Some(form) = app.projects.form.as_mut() else { return true };
                form.focus = *field;
                match field {
                    Field::Name | Field::OnArchive => {
                        if let Some(at) = self.form.at(*field, pos.0) {
                            let f = form.field_mut(*field);
                            match clicks {
                                1 => f.place(at, extend),
                                2 => f.select(nova_edit::word_at(f.text(), at)),
                                _ => f.select_all(),
                            }
                        }
                    }
                    Field::Instructions => self.form.notes.press(&mut form.instructions, pos, clicks, extend),
                }
            }
        }
        true
    }

    /// A right press at `pos`: a project's head or its dispatcher opens the
    /// project's menu there, another group's head its own, a chat's or a
    /// CLI session's row its own. True when it did.
    pub(super) fn project_menu_at(&mut self, pos: (f32, f32)) -> bool {
        let (x, y) = pos;
        let inside = |r: &nova_app::RectF| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h;
        let found = self.hits.iter().filter(|h| inside(&h.rect)).find_map(|h| match &h.action {
            BrainAction::Project(ProjectAction::Head(id)) => Some(Popup::Project { id: id.clone(), at: pos }),
            BrainAction::Select(s) => match self.app.sessions.iter().find(|i| i.id == *s) {
                Some(i) if i.role == Role::Dispatcher && i.project.is_some() => i.project.clone().map(|id| Popup::Project { id, at: pos }),
                // A chat's row: its own menu.
                Some(i) => Some(Popup::Chat { id: i.id, at: pos }),
                None => None,
            },
            // A CLI session's row: its own menu.
            BrainAction::History(crate::ui::sidebar::history::HistoryAction::Resume(i)) => {
                self.app.pasts.list.get(*i).map(|p| Popup::Past { id: p.id.clone(), at: pos })
            }
            // A folder's group: its menu moves and hides it.
            BrainAction::Group(GroupAction::Menu(group)) => Some(Popup::Group { group: group.clone(), at: pos }),
            BrainAction::Fold(Fold::Group(group)) if !self.hits.iter().any(|o| inside(&o.rect) && matches!(o.action, BrainAction::Project(ProjectAction::Head(_)))) => Some(Popup::Group { group: group.clone(), at: pos }),
            _ => None,
        });
        let Some(popup) = found else { return false };
        self.app.projects.popup = Some(popup);
        true
    }

    /// The pointer moved with a press held in the instructions: it selects.
    pub(super) fn project_drag(&mut self, pos: (f32, f32)) -> bool {
        let form = self.app.projects.form.as_mut().filter(|f| f.focus == Field::Instructions);
        form.is_some_and(|f| self.form.notes.drag_to(&mut f.instructions, pos))
    }

    /// A key while the page is open.
    pub(super) fn project_key(&mut self, cx: &mut Cx, k: &KeyEvent) {
        let tab = k.key == nova_app::Key::Tab;
        if let (true, Some(form)) = (tab, self.app.projects.form.as_mut()) {
            form.tab();
        } else if let Some((key, mods)) = nova_app::edit_key(k) {
            let layout = self.app.projects.form.as_ref().map(|f| self.form.notes.layout(&f.instructions)).unwrap_or_default();
            let effect = self.app.project_key(key, mods, &layout);
            self.clip(cx, Place::Project, effect);
        }
        cx.redraw();
    }

    /// Text pasted or dictated into the page's field in focus.
    pub(super) fn project_paste(&mut self, text: &str) {
        if let Some(form) = self.app.projects.form.as_mut() {
            form.paste(text);
        }
    }

    /// «Добавить папку…»: NovaOS's file chooser for a folder, from the last
    /// one added (or home).
    fn choose_project_folder(&mut self) {
        if self.choosing.open() {
            return;
        }
        let from = self.app.projects.form.as_ref().and_then(|f| f.folders.last().cloned()).map_or_else(nova_paths::xdg::home, Into::into);
        let pick = crate::choose::titled_folder_request(&from, w::project_folder());
        if !self.choosing.start(self.chooser.clone(), super::choose::Want::ProjectFolder, pick, self.wake.clone()) {
            self.app.projects.status = Some(w::folder_picker_failed().into());
        }
    }
}

#[cfg(test)]
mod tests;
