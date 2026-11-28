// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The CLIs' sessions put away from the sidebar, in the window
//! ([`nova_brain::shelf`]): a session row's menu (a right click, its «⋯»)
//! — «Продолжить в чате», «Убрать в архив» or «Вернуть из архива»; a
//! group's «Скрыть неактивные сессии» (done at once, the note over the
//! composer says how many with «Вернуть») and «Показать скрытые · N».

use super::project::{pop_menu_as, Pop};
use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::access::{Role, Spec};
use nova_app::Measure;
use nova_brain::project::Popup;
use nova_brain::words::shelf as w;
use nova_brain::tree::GroupId;
use nova_brain::BrainApp;
use nova_paint::Icon;

/// What a press does with the sessions put away.
#[derive(Debug, Clone, PartialEq)]
pub enum ShelfAct {
    /// A session row's «⋯»: its menu, by the session's id.
    Menu(String),
    Resume(String),
    PutAway(String),
    BringBack(String),
    /// «Скрыть неактивные сессии» of a group.
    Sweep(GroupId),
    /// «Показать скрытые» of a group, or «Не показывать скрытые».
    ShowHidden(GroupId),
    /// The note's «Вернуть»: what it says was put away comes back.
    Undo,
}

/// The open session row menu, kept inside `body`.
pub(super) fn past_menu(b: &mut B, app: &BrainApp, body: RectF, m: &mut dyn Measure) {
    let Some(Popup::Past { id, at }) = &app.projects.popup else { return };
    let Some(p) = app.past(id) else { return };
    let mut items = vec![(Icon::Spark, w::resume(), BrainAction::Shelf(ShelfAct::Resume(id.clone())))];
    items.push(match app.shelf().hides(p) {
        true => (Icon::Restore, w::bring_back(), BrainAction::Shelf(ShelfAct::BringBack(id.clone()))),
        false => (Icon::Close, w::put_away(), BrainAction::Shelf(ShelfAct::PutAway(id.clone()))),
    });
    pop_menu_as(b, body, *at, items, 1, Pop::default(), m);
}

/// A group's items of the shelf, for its menu: «Скрыть неактивные сессии»
/// while it lists CLI sessions among its chats, «Показать скрытые · N» while some are put away.
pub(super) fn group_items(app: &BrainApp, group: &GroupId) -> Vec<(Icon, String, BrainAction)> {
    let clock = super::sidebar::clock();
    let mut items = Vec::new();
    if !app.listed_in(group, &clock).is_empty() {
        items.push((Icon::Close, w::menu_sweep().to_string(), BrainAction::Shelf(ShelfAct::Sweep(group.clone()))));
    }
    let hidden = app.shelved_in(group, &clock);
    if app.shelf().shows(group) {
        items.push((Icon::Restore, w::hide_hidden().to_string(), BrainAction::Shelf(ShelfAct::ShowHidden(group.clone()))));
    } else if hidden > 0 {
        items.push((Icon::Restore, w::show_hidden(hidden), BrainAction::Shelf(ShelfAct::ShowHidden(group.clone()))));
    }
    items
}

/// What a shelf action is to a person (the accessibility tree).
pub(crate) fn spec(app: &BrainApp, a: &ShelfAct) -> Spec {
    match a {
        ShelfAct::Menu(_) => Spec::called(Role::Button, w::row_menu()),
        ShelfAct::Resume(_) => Spec::called(Role::MenuItem, w::resume()),
        ShelfAct::PutAway(_) => Spec::called(Role::MenuItem, w::put_away()),
        ShelfAct::BringBack(_) => Spec::called(Role::MenuItem, w::bring_back()),
        ShelfAct::Sweep(_) => Spec::called(Role::MenuItem, w::menu_sweep()),
        ShelfAct::ShowHidden(group) => {
            let label = group_items(app, group).into_iter().find(|i| i.2 == BrainAction::Shelf(a.clone())).map(|i| i.1).unwrap_or_default();
            Spec::called(Role::MenuItem, label)
        }
        ShelfAct::Undo => Spec::called(Role::Button, w::undo()),
    }
}

/// Do a shelf action pressed at `pos`.
pub(crate) fn act(app: &mut BrainApp, a: ShelfAct, pos: (f32, f32)) {
    // A menu's item closes its menu.
    app.projects.popup = None;
    match a {
        ShelfAct::Menu(id) => app.projects.popup = Some(Popup::Past { id, at: pos }),
        ShelfAct::Resume(id) => {
            if let Some(i) = app.pasts.list.iter().position(|p| p.id == id) {
                app.continue_past(i);
            }
        }
        ShelfAct::PutAway(id) => app.put_away(&id),
        ShelfAct::BringBack(id) => app.bring_back(&id),
        ShelfAct::Sweep(group) => app.sweep(&group, &super::sidebar::clock()),
        ShelfAct::ShowHidden(group) => app.toggle_shelved_shown(&group),
        ShelfAct::Undo => app.undo_put_away(),
    }
}
