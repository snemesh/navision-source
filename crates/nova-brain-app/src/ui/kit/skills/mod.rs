// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Навыки» of «Настроить», as Claude Code's Customize lists skills and
//! lets them be added: a search over the skills the folder has and the
//! catalogs ([`nova_brain::kit::skills`]), «Новый навык» and «Установить»
//! with their one-line forms, the line of the job running or of what it
//! came to, and under it the list ([`rows`]) — or a catalog's skill looked
//! at before it is installed ([`preview`]).

mod preview;
mod rows;

use super::{Area, KitAction};
use crate::ui::field::{FieldSpots, FIELD_H};
use crate::ui::{BrainAction, B};
use crate::words::kit::skills as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::kit::form::Field;
use nova_brain::kit::skills::{Busy, Form, Place, Said};
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, Tint};

/// A press on the tab.
#[derive(Debug, Clone, PartialEq)]
pub enum SkillAction {
    /// A skill's file, in the editor.
    Open(String),
    /// «Новый навык» or «Установить»: its form opens (or closes).
    Form(Form),
    /// «В проект» / «Мне» of «Новый навык».
    New(Place),
    /// «В проект» / «Мне» of «Установить».
    Install(Place),
    /// «Удалить» on a skill (its file): asked to be confirmed.
    Remove(String),
    /// The removal confirmed, or not.
    RemoveYes,
    RemoveNo,
    /// «Посмотреть» on a catalog's skill, by its key (the list reorders
    /// as the catalogs answer).
    Look(String),
    /// Back from a preview or a choice.
    Back,
    /// «В проект» / «Мне» on a preview.
    Get(Place),
    /// «Установить» on one of a source's several skills.
    Choose(usize),
    /// «Отмена» of the job running.
    Cancel,
}

fn act(a: SkillAction) -> BrainAction {
    BrainAction::Kit(KitAction::Skills(a))
}

/// The tab under the tabs.
pub(super) fn body(b: &mut B, app: &mut BrainApp, spots: &mut FieldSpots, a: Area, m: &mut dyn Measure) {
    let mut y = top(b, app, spots, a, m);
    y = status(b, app, a, y, m);
    let s = &app.projects.kit.skills;
    if s.preview.is_some() {
        preview::body(b, app, a, y, m);
    } else if s.choosing() {
        rows::choices(b, app, a, y, m);
    } else {
        rows::list(b, app, a, y, m);
    }
}

/// The search with «Новый навык» and «Установить» at its right, and the
/// form open under it; returns the y below.
fn top(b: &mut B, app: &BrainApp, spots: &mut FieldSpots, a: Area, m: &mut dyn Measure) -> f32 {
    let form = app.projects.kit.skills.form;
    let chosen = |b: &B, on: bool, button: Button<'static>| if on { button.tint(Tint::Accent(b.theme.accent.chosen[1])) } else { button };
    let install = chosen(b, form == Form::Install, Button::new(w::install(), Size::M).icon(Icon::Download));
    let new = chosen(b, form == Form::New, Button::new(w::new_skill(), Size::M).icon(Icon::Plus));
    let (iw, nw) = (install.width(m), new.width(m));
    let by = a.y + (FIELD_H - Size::M.height()) / 2.0;
    let right = a.x + a.w;
    b.button("kp-skill-install", right - iw, by, install, act(SkillAction::Form(Form::Install)), m);
    b.button("kp-skill-new", right - iw - 8.0 - nw, by, new, act(SkillAction::Form(Form::New)), m);
    let fw = (a.w - iw - nw - 24.0).max(120.0);
    super::field(b, app, spots, Field::Search, RectF::new(a.x, a.y, fw, FIELD_H), w::search_hint(), m);
    let mut y = a.y + FIELD_H + 10.0;
    let (field, hint, note) = match form {
        Form::None => return y,
        Form::New => (Field::SkillName, w::name_hint(), w::new_note()),
        Form::Install => (Field::SkillSource, w::source_hint(), w::install_note()),
    };
    let busy = app.projects.kit.skills.busy.is_some();
    let go = |p| if form == Form::New { act(SkillAction::New(p)) } else { act(SkillAction::Install(p)) };
    let mine = Button::new(w::to_mine(), Size::M).disabled(busy);
    let project = Button::new(w::to_project(), Size::M).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(busy);
    let (mw, pw) = (mine.width(m), project.width(m));
    b.button("kp-skill-mine", right - mw, y + (FIELD_H - Size::M.height()) / 2.0, mine, go(Place::Mine), m);
    b.button("kp-skill-project", right - mw - 8.0 - pw, y + (FIELD_H - Size::M.height()) / 2.0, project, go(Place::Project), m);
    super::field(b, app, spots, field, RectF::new(a.x, y, (a.w - mw - pw - 24.0).max(120.0), FIELD_H), hint, m);
    y += FIELD_H + 6.0;
    super::note(b, a, y, note, m)
}

/// The job running with its «Отмена», or what the last one came to;
/// returns the y below.
fn status(b: &mut B, app: &BrainApp, a: Area, y: f32, m: &mut dyn Measure) -> f32 {
    let s = &app.projects.kit.skills;
    if let Some(busy) = &s.busy {
        let text = match busy {
            Busy::Creating(n) => w::creating(n),
            Busy::Fetching(n) => w::fetching(n),
            Busy::Installing(n) => w::installing(n),
            Busy::Removing(n) => w::removing(n),
            Busy::Looking(n) => w::looking(n),
        };
        let cancel = Button::new(w::cancel(), Size::S);
        let cw = cancel.width(m);
        b.button("kp-skill-cancel", a.x + a.w - cw, y, cancel, act(SkillAction::Cancel), m);
        let st = b.ts(13.0, 500, b.text2());
        b.line(a.x + 2.0, y, Size::S.height(), m.ellipsize(&text, a.w - cw - 12.0, &st), st);
        return y + Size::S.height() + 10.0;
    }
    let Some(said) = &s.said else { return y };
    let (text, color) = match said {
        Said::Created(n) => (w::created(n), b.theme.accent.success),
        Said::Installed(n, Place::Project) => (w::installed_project(n), b.theme.accent.success),
        Said::Installed(n, Place::Mine) => (w::installed_mine(n), b.theme.accent.success),
        Said::Removed(n) => (w::removed(n), b.text2()),
        Said::Failed(why) => (why.clone(), b.theme.accent.danger),
    };
    let st = b.ts(13.0, 500, color);
    let mut y = y;
    for r in nova_paint::wrap::ranges(&text, a.w - 4.0, &st, m) {
        b.line(a.x + 2.0, y, 20.0, text[r].trim(), st);
        y += 20.0;
    }
    y + 8.0
}

#[cfg(test)]
mod tests;
