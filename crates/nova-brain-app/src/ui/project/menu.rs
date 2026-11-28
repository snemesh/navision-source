// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A group's menu in the sidebar — its head's «⋯», or a right click on
//! its head or on its project's dispatcher. A project's: «Новая задача в
//! проекте», «Диспетчер проекта», «Доска проекта», «Статус проекта» (its dispatcher asked
//! for a brief of the tasks), «Изменить проект…», «Архивировать
//! завершённые…», «Удалить проект…» (its card: [`crate::ui::forget`]) (a folder's group
//! that is no project the first two, made a project on the press), the
//! group's CLI sessions' «Скрыть неактивные сессии» and «Показать скрытые»
//! ([`crate::ui::shelf`]); then for any group
//! «Переместить выше / ниже» and «В архив»; at the pointer.

use crate::words::side as w;
use super::roles::{card, frame};
use super::{ProjectAction, B};
use crate::ui::sidebar::arrange::{self, GroupAction};
use crate::ui::forget::ForgetAct;
use crate::ui::tidy::TidyAct;
use crate::ui::BrainAction;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::project::Popup;
use nova_brain::tree::{Group, GroupId};
use nova_brain::BrainApp;
use nova_paint::{Icon, PlateStyle};

const W: f32 = 240.0;

const ROW: f32 = 30.0;
const PAD: f32 = 6.0;

/// How many rows fit in a menu without a separator, including its padding and window margin.
pub(in crate::ui) fn rows_in(height: f32) -> usize {
    ((height - 16.0 - 2.0 * PAD) / ROW) as usize
}

/// A line between the project's items and the group's.
const SEP: f32 = 9.0;

/// The open group menu, kept inside `body`.
pub(in crate::ui) fn project_menu(b: &mut B, app: &BrainApp, body: RectF, m: &mut dyn Measure) {
    let (project, group, at) = match &app.projects.popup {
        Some(Popup::Project { id, at }) => {
            let title = app.known_project(id).map(|p| p.name).unwrap_or_default();
            (Some(id), GroupId { key: Group::project_key(id), title }, *at)
        }
        Some(Popup::Group { group, at }) => (None, group.clone(), *at),
        _ => return,
    };
    let mut items: Vec<(Icon, &str, BrainAction)> = match project {
        Some(id) => vec![
            (Icon::Plus, w::new_task_in_project(), BrainAction::Project(ProjectAction::NewChat(id.clone()))),
            (Icon::Spark, w::project_dispatcher(), BrainAction::Project(ProjectAction::Dispatcher(id.clone()))),
            (Icon::Columns, nova_brain::words::board::title(), BrainAction::Board(crate::ui::board_page::BoardAct::Show(id.clone()))),
            (Icon::Pulse, w::project_status(), BrainAction::Project(ProjectAction::Status(id.clone()))),
            (Icon::Edit, w::edit_project(), BrainAction::Project(ProjectAction::Edit(id.clone()))),
            (Icon::Trash, nova_brain::words::tidy::menu_finished(), BrainAction::Tidy(TidyAct::Finished(id.clone()))),
            (Icon::Trash, w::delete_project(), BrainAction::Forget(ForgetAct::Ask(id.clone()))),
        ],
        // A folder that is no project yet: the same two, the folder made one on the press.
        None if app.group_folder(&group.key, &crate::ui::sidebar::clock()).is_some() => vec![
            (Icon::Plus, w::new_task_in_project(), BrainAction::Group(GroupAction::NewTask(group.clone()))),
            (Icon::Spark, w::project_dispatcher(), BrainAction::Group(GroupAction::Dispatcher(group.clone()))),
        ],
        None => Vec::new(),
    };
    // The group's CLI sessions: put the old ones away, show those put away.
    let shelf = crate::ui::shelf::group_items(app, &group);
    items.extend(shelf.iter().map(|(icon, label, a)| (*icon, label.as_str(), a.clone())));
    let own = items.len();
    if !group.title.is_empty() {
        items.extend(arrange::items(app, &group).into_iter().map(|(icon, label, a)| (icon, label, BrainAction::Group(a))));
    }
    pop_menu(b, body, at, items, own, m);
}

/// A menu of `items` at `at` (kept inside `body`), as a group's: an icon
/// and words a row, a line after the first `own` when more follow.
pub(in crate::ui) fn pop_menu(b: &mut B, body: RectF, at: (f32, f32), items: Vec<(Icon, &str, BrainAction)>, own: usize, m: &mut dyn Measure) {
    pop_menu_as(b, body, at, items, own, Pop::default(), m);
}

/// How a [`pop_menu`] stands among others.
#[derive(Debug, Clone, Copy, Default)]
pub(in crate::ui) struct Pop {
    /// A submenu: its menu's backdrop is its own, a press on the menu beside it is the menu's.
    pub sub: bool,
    /// The row whose submenu is open: lit while it is.
    pub open: Option<usize>,
    /// A width of its own, for long rows (`None`: a menu's).
    pub width: Option<f32>,
}

/// [`pop_menu`] as `pop` says.
pub(in crate::ui) fn pop_menu_as(b: &mut B, body: RectF, at: (f32, f32), items: Vec<(Icon, &str, BrainAction)>, own: usize, pop: Pop, m: &mut dyn Measure) {
    let sep = if own > 0 && items.len() > own { SEP } else { 0.0 };
    let h = 2.0 * PAD + items.len() as f32 * ROW + sep;
    let width = pop.width.unwrap_or(W);
    let x = at.0.min(body.x + body.w - width - 8.0).max(body.x + 8.0);
    let y = at.1.min(body.y + body.h - h - 8.0).max(body.y + 8.0);
    let r = RectF::new(x, y, width, h);
    if pop.sub {
        card(b, r);
    } else {
        frame(b, r, body);
    }
    let mut top = r.y + PAD;
    for (i, (icon, label, action)) in items.into_iter().enumerate() {
        if i == own && sep > 0.0 {
            let line = b.p.line;
            b.plate("pj-menu-sep", RectF::new(r.x + PAD + 6.0, top + SEP / 2.0 - 0.5, r.w - 2.0 * PAD - 12.0, 1.0), PlateStyle::fill(0.0, line, line));
            top += SEP;
        }
        let row = RectF::new(r.x + PAD, top, r.w - 2.0 * PAD, ROW);
        let pointed = b.menu_hover.is_some_and(|(x, y)| x >= row.x && x < row.x + row.w && y >= row.y && y < row.y + row.h);
        if pop.open == Some(i) || pointed {
            let tint = b.p.hover;
            b.plate("pj-menu-open", row, PlateStyle::fill(7.0, tint, tint));
        }
        b.icon(RectF::new(row.x + 10.0, row.y + (ROW - 14.0) / 2.0, 14.0, 14.0), icon, b.text2());
        let st = b.ts(13.5, 400, b.text1());
        b.line(row.x + 32.0, row.y, ROW, m.ellipsize(label, row.w - 42.0, &st), st);
        b.hit(row, action);
        top += ROW;
    }
}
