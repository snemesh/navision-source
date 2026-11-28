// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The project page and a project's menu for screen readers and agents:
//! what each control is to a person (a role's pop-up button is called by
//! its role and slot — «Задачи: агент» — and tells its choice as its
//! value), and the text a client may put in the name, the instructions
//! and the command on archive.

use crate::words::transcript as w;
use super::BrainWindow;
use crate::ui::ProjectAction;
use nova_app::{
    access::{Act, Role, Spec},
    Cx,
};
use nova_brain::project::roles::{self, Slot, Value};
use nova_brain::project::Field;
use nova_brain::{BrainApp, Draft};

/// What `a` is to a person; `None` for what takes only the pointer.
pub fn spec(app: &BrainApp, a: &ProjectAction) -> Option<Spec> {
    use Role::*;
    let page = &app.projects;
    let form = page.form.as_ref();
    let name = |id: &str| app.known_project(id).or_else(|| page.list.iter().find(|p| p.id == id).cloned()).map_or_else(|| id.to_string(), |p| p.name);
    Some(match a {
        ProjectAction::New => Spec::named(Button, crate::words::side::new_project()),
        ProjectAction::Edit(_) => Spec::called(MenuItem, crate::words::side::edit_project()),
        ProjectAction::NewChat(id) if page.popup.is_some() => Spec::called(MenuItem, w::new_in_named(&name(id))),
        ProjectAction::NewChat(id) => Spec::called(Button, w::new_in_named(&name(id))),
        ProjectAction::Dispatcher(_) => Spec::called(MenuItem, crate::words::side::project_dispatcher()),
        ProjectAction::Status(_) => Spec::called(MenuItem, crate::words::side::project_status()),
        ProjectAction::Menu(id) => Spec::called(Button, w::project_menu(&name(id))),
        ProjectAction::Close => Spec::named(Button, crate::words::side::cancel()),
        ProjectAction::Save => Spec::named(Button, crate::words::side::save()).disabled(page.busy),
        ProjectAction::Delete if page.confirm => Spec::called(Button, crate::words::side::delete()),
        ProjectAction::Delete => Spec::called(Button, w::delete_project()),
        ProjectAction::Keep => Spec::named(Button, crate::words::side::keep()),
        ProjectAction::Field(f) => {
            let text = form.map(|x| x.field(*f).text().to_string()).unwrap_or_default();
            Spec::called(TextField, f.label()).value(text).focused(page.open && form.is_some_and(|x| x.focus == *f))
        }
        ProjectAction::RemovePushed => Spec::called(Switch, crate::words::side::remove_pushed()).checked(form.is_some_and(|f| f.remove_pushed)),
        ProjectAction::AddFolder => Spec::called(Button, w::add_folder()),
        ProjectAction::RemoveFolder(i) => Spec::called(Button, w::remove_folder(form.and_then(|x| x.folders.get(*i)).map_or("", |s| s.as_str()))),
        ProjectAction::Open(role, slot) => {
            let shown = form.map(|x| roles::shown(x, *role, *slot, page.agents.as_deref(), app.role_models(), &app.profiles.list).0).unwrap_or_default();
            let open = page.popup == Some(nova_brain::project::Popup::Role(*role, *slot));
            Spec::called(Button, format!("{}: {}", roles::about(*role).0, slot.label().to_lowercase())).value(shown).checked(open)
        }
        ProjectAction::Pick(role, value) => {
            // Called as drawn: a model by its name in the CLI's list.
            let slot = match value {
                Value::Agent(_) | Value::Login(..) | Value::Server(..) => Slot::Agent,
                Value::Model(_) => Slot::Model,
                Value::Effort(_) => Slot::Effort,
            };
            let drawn = form.and_then(|f| roles::choices(f, *role, slot, page.agents.as_deref(), app.role_models(), &app.profiles.list)).and_then(|list| list.into_iter().find(|c| c.value == *value)).map(|c| c.label);
            Spec::called(MenuItem, drawn.unwrap_or_else(|| roles::settings().to_string()))
        }
        ProjectAction::Head(_) | ProjectAction::Page | ProjectAction::Popup | ProjectAction::ClosePopup => return None,
    })
}

impl BrainWindow {
    /// Focus and text for the page's fields; false for the rest (a click at the centre).
    pub(super) fn project_access_do(&mut self, cx: &mut Cx, a: &ProjectAction, act: &Act) -> bool {
        let (ProjectAction::Field(field), Some(form)) = (a, self.app.projects.form.as_mut()) else { return false };
        match act {
            Act::Focus => form.focus = *field,
            Act::SetValue(text) => {
                form.focus = *field;
                *form.field_mut(*field) = match field {
                    Field::Name | Field::OnArchive => Draft::new(&text.lines().map(str::trim).collect::<Vec<_>>().join(" ")),
                    Field::Instructions => Draft::new(text),
                };
            }
            _ => return false,
        }
        cx.redraw();
        true
    }
}
