// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The project page in place of the chat (`design/brain/index.html?page=project`),
//! as the «Профили» page is: the title with «Отмена» and «Сохранить», then
//! cards — the name, the folders (the first the main one, × each, «Добавить
//! папку…»), the instructions (`notes`), the roles with their agents
//! (`roles`), what is done when a chat is archived (`archive`) — and
//! «Удалить проект…», asked before it is done. The page
//! scrolls when the window is short. A project's menu in the sidebar
//! (`menu`) opens the page too. The model is `nova_brain::project`.

mod archive;
mod menu;
mod notes;
mod roles;

pub(super) use menu::{pop_menu_as, project_menu, rows_in, Pop};
pub(super) use roles::frame;
pub(super) use roles::card as menu_card;
pub(super) use notes::{height_of as lines_height, lined, Lined};

use crate::words::side as w;
use super::field::{field_of, FieldSpots, Shown, FIELD_H};
use super::{BrainAction, B};
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::project::roles::{Slot, Value};
use nova_brain::project::{Field, Form, Role};
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, PlateStyle, Tint};

/// What a press on the page (or on a project in the sidebar) does.
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectAction {
    /// «Новый проект».
    New,
    /// «Изменить проект…» of project `id`.
    Edit(String),
    /// A new session in project `id`.
    NewChat(String),
    /// Show project `id`'s dispatcher (made on first use).
    Dispatcher(String),
    /// «Статус проекта»: project `id`'s dispatcher shown and asked for a brief of its tasks.
    Status(String),
    /// The «⋯» of project `id`'s head: its menu.
    Menu(String),
    /// Under a project's head in the sidebar: a right click opens its menu.
    Head(String),
    Close,
    Save,
    /// «Удалить проект…», and «Удалить» when asked.
    Delete,
    /// «Оставить»: not deleted after all.
    Keep,
    Field(Field),
    AddFolder,
    RemoveFolder(usize),
    /// A role's pop-up button: open or close its menu.
    Open(Role, Slot),
    Pick(Role, Value),
    /// «Удалять рабочее дерево, если все коммиты отправлены»: flip it.
    RemovePushed,
    /// A press inside a menu, on nothing it offers; beside it (closes it).
    Popup,
    ClosePopup,
    /// The page's background: the wheel scrolls it.
    Page,
}

/// Claude Code's reading width.
const WIDTH: f32 = 720.0;
const CARD_PAD: f32 = 16.0;
const LABEL: f32 = 24.0;
const FOLDER: f32 = 32.0;
const CARD_GAP: f32 = 12.0;

/// The page in `main`; `body`: the whole window, for its menus.
pub(super) fn page(b: &mut B, app: &mut BrainApp, spots: &mut FieldSpots, main: RectF, body: RectF, focused: bool, m: &mut dyn Measure) {
    spots.clear();
    b.hit(main, BrainAction::Project(ProjectAction::Page));
    let w = (main.w - 2.0 * super::g::PAD).clamp(200.0, WIDTH);
    let x = main.x + (main.w - w) / 2.0;
    let top = main.y + 18.0;
    let full = height(b, app, w, m);
    let room = main.h - 18.0;
    app.projects.scroll = app.projects.scroll.clamp(0.0, (full - room).max(0.0));
    let mut y = top - app.projects.scroll;
    b.clip(Some(main));
    let page = &app.projects;
    let ts = b.ts(18.0, 600, b.text1());
    let title = match &page.form {
        Some(f) if f.is_new() => w::new_project().to_string(),
        Some(f) => w::project_named(f.was_named()),
        None => w::project().into(),
    };
    let save = Button::new(w::save(), Size::M).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(page.busy || page.form.is_none());
    let sw = save.width(m);
    b.button("pj-save", x + w - sw, y - 1.0, save, BrainAction::Project(ProjectAction::Save), m);
    let cancel = Button::new(w::cancel(), Size::M);
    let cw = cancel.width(m);
    b.button("pj-cancel", x + w - sw - 8.0 - cw, y - 1.0, cancel, BrainAction::Project(ProjectAction::Close), m);
    b.line(x, y, 30.0, m.ellipsize(&title, w - sw - cw - 24.0, &ts), ts);
    y += 40.0;
    let ss = b.ts(12.5, 400, b.text2());
    for r in nova_paint::wrap::ranges(w::about_project(), w, &ss, m) {
        b.line(x, y, 18.0, w::about_project()[r].trim(), ss);
        y += 18.0;
    }
    y += 6.0;
    if let Some(status) = &page.status {
        let color = if page.busy || page.listing { b.text2() } else { b.theme.accent.danger };
        let st = b.ts(12.5, 500, color);
        for r in nova_paint::wrap::ranges(status, w, &st, m) {
            b.line(x, y, 18.0, status[r].trim().to_string(), st);
            y += 18.0;
        }
        y += 6.0;
    }
    let Some(form) = &page.form else {
        b.clip(None);
        return;
    };
    let inner = w - 2.0 * CARD_PAD;
    // The name.
    let at = card(b, x, y, w, LABEL + FIELD_H, (nova_brain::words::forms::name(), ""), m);
    let shown = Shown { key: Field::Name.into(), action: BrainAction::Project(ProjectAction::Field(Field::Name)), draft: &form.name, shown: form.name.text().to_string(), hint: Field::Name.hint() };
    field_of(b, spots, shown, RectF::new(at.x, at.y, inner, FIELD_H), focused && form.focus == Field::Name, m);
    y += card_h(LABEL + FIELD_H) + CARD_GAP;
    // The folders.
    let fh = folders_h(form);
    let at = card(b, x, y, w, LABEL + fh, (w::folders(), w::folders_sub()), m);
    folders(b, form, at, m);
    y += card_h(LABEL + fh) + CARD_GAP;
    // The instructions.
    let nh = notes::height(b, &form.instructions, inner, m);
    let at = card(b, x, y, w, LABEL + nh, (nova_brain::words::forms::instructions(), w::instructions_sub()), m);
    notes::notes(b, &mut spots.notes, &form.instructions, RectF::new(at.x, at.y, inner, nh), focused && form.focus == Field::Instructions, m);
    y += card_h(LABEL + nh) + CARD_GAP;
    // The roles.
    let rh = roles::height(b, form, inner, m);
    let at = card(b, x, y, w, LABEL + rh, (w::roles(), w::roles_sub()), m);
    let anchor = roles::rows(b, app, form, RectF::new(at.x, at.y, inner, rh), m);
    y += card_h(LABEL + rh) + CARD_GAP;
    // What is done when a chat is archived.
    let ah = archive::height(b, inner, m);
    let at = card(b, x, y, w, LABEL + ah, (w::on_archive(), w::on_archive_sub()), m);
    archive::draw(b, spots, form, RectF::new(at.x, at.y, inner, ah), focused, m);
    y += card_h(LABEL + ah) + CARD_GAP;
    foot(b, app, form, x, y, w, m);
    b.clip(None);
    if let Some(open) = anchor {
        roles::menu(b, app, form, open, body, m);
    }
}

/// The page's whole height at width `w`, for its scroll.
fn height(b: &B, app: &BrainApp, w: f32, m: &mut dyn Measure) -> f32 {
    let ss = b.ts(12.5, 400, b.text2());
    let mut h = 40.0 + nova_paint::wrap::ranges(w::about_project(), w, &ss, m).len() as f32 * 18.0 + 6.0;
    if let Some(status) = &app.projects.status {
        h += nova_paint::wrap::ranges(status, w, &ss, m).len() as f32 * 18.0 + 6.0;
    }
    let Some(form) = &app.projects.form else { return h };
    let inner = w - 2.0 * CARD_PAD;
    let parts = [FIELD_H, folders_h(form), notes::height(b, &form.instructions, inner, m), roles::height(b, form, inner, m), archive::height(b, inner, m)];
    for inside in parts {
        h += card_h(LABEL + inside) + CARD_GAP;
    }
    h + Size::M.height() + 24.0
}

fn card_h(inside: f32) -> f32 {
    inside + 2.0 * 14.0
}

/// A card at `y` with its label (and a quiet word after it); returns
/// where its content goes (its width is the card's inside).
fn card(b: &mut B, x: f32, y: f32, w: f32, inside: f32, (label, quiet): (&str, &str), m: &mut dyn Measure) -> RectF {
    let r = RectF::new(x, y, w, card_h(inside));
    b.frost("pj-card", r, 14.0);
    let ls = b.ts(11.5, 600, b.text2());
    let (lx, ly) = (r.x + CARD_PAD, r.y + 12.0);
    b.line(lx, ly, 16.0, label, ls);
    if !quiet.is_empty() {
        let qs = b.ts(11.5, 400, b.p.text_tertiary);
        let at = lx + m.text_width(label, &ls) + 8.0;
        b.line(at, ly, 16.0, m.ellipsize(quiet, r.x + r.w - CARD_PAD - at, &qs), qs);
    }
    RectF::new(r.x + CARD_PAD, r.y + 14.0 + LABEL, w - 2.0 * CARD_PAD, inside - LABEL)
}

fn folders_h(form: &Form) -> f32 {
    form.folders.len().max(1) as f32 * FOLDER + 32.0
}

/// The folders, one row each (the first marked «главная»), and «Добавить папку…».
fn folders(b: &mut B, form: &Form, r: RectF, m: &mut dyn Measure) {
    let mut y = r.y;
    if form.folders.is_empty() {
        let st = b.ts(13.0, 400, b.p.text_tertiary);
        b.line(r.x + 10.0, y, FOLDER, w::no_folders(), st);
        y += FOLDER;
    }
    let home = nova_paths::xdg::home();
    for (i, folder) in form.folders.iter().enumerate() {
        if i > 0 {
            let c = b.p.line;
            b.plate("pj-folder-line", RectF::new(r.x, y, r.w, 1.0), PlateStyle::fill(0.0, c, c));
        }
        b.icon(RectF::new(r.x + 10.0, y + (FOLDER - 16.0) / 2.0, 16.0, 16.0), Icon::Folder, b.text2());
        let x_btn = RectF::new(r.x + r.w - 28.0, y + (FOLDER - 22.0) / 2.0, 22.0, 22.0);
        b.icon(RectF::new(x_btn.x + 5.0, x_btn.y + 5.0, 12.0, 12.0), Icon::Close, b.p.text_tertiary);
        b.hit(x_btn, BrainAction::Project(ProjectAction::RemoveFolder(i)));
        let mut right = x_btn.x - 8.0;
        if i == 0 {
            let bs = b.ts(11.0, 500, b.theme.accent.nova);
            let bw = m.text_width(w::main_folder(), &bs) + 14.0;
            let badge = RectF::new(right - bw, y + (FOLDER - 18.0) / 2.0, bw, 18.0);
            let tint = b.theme.accent.nova.with_alpha(if b.dark { 0.16 } else { 0.10 });
            b.plate("pj-main", badge, PlateStyle::fill(9.0, tint, tint));
            b.line(badge.x + 7.0, badge.y, badge.h, w::main_folder(), bs);
            right = badge.x - 8.0;
        }
        let shown = nova_paths::xdg::tilde_in(std::path::Path::new(folder), &home);
        let ps = b.mono(12.5, b.text1());
        let px = r.x + 36.0;
        b.line(px, y, FOLDER, m.ellipsize(&shown, right - px, &ps), ps);
        y += FOLDER;
    }
    let add = RectF::new(r.x, y + 2.0, 180.0, 28.0);
    b.icon(RectF::new(add.x + 10.0, add.y + 7.0, 14.0, 14.0), Icon::Plus, b.theme.accent.nova);
    let st = b.ts(13.5, 500, b.theme.accent.nova);
    b.line(add.x + 32.0, add.y, add.h, w::add_folder(), st);
    b.hit(add, BrainAction::Project(ProjectAction::AddFolder));
}

/// «Удалить проект…», or the question before it is done.
fn foot(b: &mut B, app: &BrainApp, form: &Form, x: f32, y: f32, w: f32, m: &mut dyn Measure) {
    if form.is_new() {
        return;
    }
    let page = &app.projects;
    if page.confirm {
        let st = b.ts(13.0, 400, b.text2());
        let ask = w::delete_ask(form.was_named());
        let delete = Button::new(w::delete(), Size::M).tint(Tint::Accent(b.theme.accent.danger)).disabled(page.busy);
        let dw = delete.width(m);
        let keep = Button::new(w::keep(), Size::M);
        let kw = keep.width(m);
        b.button("pj-delete-yes", x + w - dw, y, delete, BrainAction::Project(ProjectAction::Delete), m);
        b.button("pj-delete-no", x + w - dw - 8.0 - kw, y, keep, BrainAction::Project(ProjectAction::Keep), m);
        b.line(x, y, Size::M.height(), m.ellipsize(&ask, w - dw - kw - 24.0, &st), st);
    } else {
        let delete = Button::new(w::delete_project(), Size::M).icon(Icon::Trash).disabled(page.busy);
        b.button("pj-delete", x, y, delete, BrainAction::Project(ProjectAction::Delete), m);
    }
}

#[cfg(test)]
mod tests;
