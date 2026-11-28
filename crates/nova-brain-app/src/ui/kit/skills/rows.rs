// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tab's list: the skills the folder has (filtered by the search, each
//! with «Открыть» and, for the project's and the user's own, «Удалить»
//! that asks first), then what the catalogs found for the search with
//! «Посмотреть»; and the choice of a source with several skills.

use super::{act, SkillAction};
use crate::ui::kit::{empty, from, lines, list as scrolled, mark, note, Area};
use crate::ui::B;
use crate::words::kit::skills as w;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::kit::form::Field;
use nova_brain::kit::read::{From, Item};
use nova_brain::kit::skills::catalog::Entry;
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, Icon, Tint};

/// One row of the list.
enum Row {
    Mine(Item),
    /// «В каталогах», with what the search is doing.
    Head,
    Found(Entry),
    /// A grey line (a catalog that failed, nothing found).
    Note(String),
}

/// The skills, then the catalogs' finds; from `y` to the area's bottom.
pub(super) fn list(b: &mut B, app: &mut BrainApp, a: Area, y: f32, m: &mut dyn Measure) {
    let Some(found) = app.kit() else { return };
    let typed = app.projects.kit.form.text(Field::Search).trim().to_string();
    let s = &app.projects.kit.skills;
    let mine: Vec<Item> = found.skills.iter().filter(|i| nova_brain::kit::skills::catalog::matches(&typed, &i.name, &i.about)).cloned().collect();
    let mut rows: Vec<Row> = mine.into_iter().map(Row::Mine).collect();
    if found.skills.is_empty() && typed.is_empty() {
        let y = empty(b, a, y, w::no_skills(), m);
        note(b, a, y + 10.0, w::press_enter(), m);
        return;
    }
    if rows.is_empty() && !typed.is_empty() {
        rows.push(Row::Note(w::no_match(&typed)));
    }
    let asked = !s.query.is_empty() && s.query == typed;
    if asked {
        rows.push(Row::Head);
        rows.extend(s.results.iter().cloned().map(Row::Found));
        rows.extend(s.failed.iter().map(|(name, why)| Row::Note(w::catalog_failed(name, why))));
        if !s.searching() && s.results.is_empty() {
            rows.push(Row::Note(w::nothing_found().into()));
        }
    } else if !typed.is_empty() {
        rows.push(Row::Note(w::press_enter().into()));
    }
    let removing = s.removing.clone();
    let (searching, busy) = (s.searching(), s.busy.is_some());
    let mut scroll = app.projects.kit.scroll;
    scrolled(b, &mut scroll, a, y, rows.len(), &mut |b, i, at| match &rows[i] {
        Row::Mine(item) => mine_row(b, item, removing.as_ref().is_some_and(|p| Some(p) == item.path.as_ref()), busy, at, m),
        Row::Head => head(b, searching, at, m),
        Row::Found(e) => found_row(b, e, busy, at, m),
        Row::Note(text) => {
            let ns = b.ts(12.5, 400, b.p.text_tertiary);
            b.line(at.x + 2.0, at.y, at.h, m.ellipsize(text, at.w - 4.0, &ns), ns);
        }
    });
    app.projects.kit.scroll = scroll;
}

/// A skill or a command of the folder: `/name`, where it comes from,
/// what it does, «Открыть» and «Удалить» — or, asked to go, the question.
fn mine_row(b: &mut B, s: &Item, asking: bool, busy: bool, at: RectF, m: &mut dyn Measure) {
    b.frost("kp-row", at, 14.0);
    mark(b, at, Icon::Spark, false);
    let by = at.y + (at.h - Size::S.height()) / 2.0;
    let mut right = at.x + at.w - 12.0;
    let path = s.path.as_ref().map(|p| p.to_string_lossy().into_owned());
    if asking {
        let no = Button::new(w::keep(), Size::S);
        right -= no.width(m);
        b.button("kp-skill-keep", right, by, no, act(SkillAction::RemoveNo), m);
        let yes = Button::new(w::remove(), Size::S).tint(Tint::Accent(b.theme.accent.danger)).disabled(busy);
        right -= yes.width(m) + 8.0;
        b.button("kp-skill-yes", right, by, yes, act(SkillAction::RemoveYes), m);
        let room = (right - 12.0 - at.x - 42.0).max(40.0);
        let name = format!("/{}", s.name);
        lines(b, at, room, &w::remove_ask(&name), "", &s.about, false, m);
        return;
    }
    let removable = matches!(s.from, From::Project | From::Mine);
    if let (Some(path), true) = (&path, removable) {
        let rm = Button::new(w::remove(), Size::S).disabled(busy);
        right -= rm.width(m);
        b.button("kp-skill-rm", right, by, rm, act(SkillAction::Remove(path.clone())), m);
        right -= 8.0;
    }
    if let Some(path) = path {
        let open = Button::new(w::open_file(), Size::S);
        right -= open.width(m);
        b.button("kp-open", right, by, open, act(SkillAction::Open(path)), m);
        right -= 12.0;
    }
    let room = (right - at.x - 42.0).max(40.0);
    lines(b, at, room, &format!("/{}", s.name), &from(&s.from), &s.about, false, m);
}

/// «В каталогах», and «Ищу…» while they answer.
fn head(b: &mut B, searching: bool, at: RectF, m: &mut dyn Measure) {
    let hs = b.ts(13.0, 600, b.text1());
    let hw = m.text_width(w::in_catalogs(), &hs);
    let y = at.y + at.h - 26.0;
    b.line(at.x + 2.0, y, 22.0, w::in_catalogs(), hs);
    if searching {
        let ss = b.ts(12.5, 400, b.p.text_tertiary);
        b.line(at.x + hw + 14.0, y, 22.0, w::searching(), ss);
    }
}

/// A catalog's skill: its name, the catalog, what it does (or where it is
/// and how many installed it), and «Посмотреть».
fn found_row(b: &mut B, e: &Entry, busy: bool, at: RectF, m: &mut dyn Measure) {
    b.frost("kp-row", at, 14.0);
    mark(b, at, Icon::Download, true);
    let look = Button::new(w::look(), Size::S).disabled(busy);
    let right = at.x + at.w - 12.0 - look.width(m);
    b.button("kp-skill-look", right, at.y + (at.h - Size::S.height()) / 2.0, look, act(SkillAction::Look(e.key())), m);
    let room = (right - 12.0 - at.x - 42.0).max(40.0);
    lines(b, at, room, &e.name, &e.catalog, &under(e), false, m);
}

/// The line under a catalog's skill.
pub(super) fn under(e: &Entry) -> String {
    let installs = e.installs.map(|n| w::INSTALLS.count(n as usize));
    let what = if e.about.is_empty() { e.from.clone() } else { e.about.clone() };
    match installs {
        Some(n) => format!("{what} · {n}"),
        None => what,
    }
}

/// The skills of a source with several, each with «Установить».
pub(super) fn choices(b: &mut B, app: &mut BrainApp, a: Area, y: f32, m: &mut dyn Measure) {
    let s = &app.projects.kit.skills;
    let found = s.choices.clone();
    let busy = s.busy.is_some();
    let back = Button::new(w::back(), Size::S).icon(Icon::ChevLeft);
    let bw = b.button("kp-skill-back", a.x, y, back, act(SkillAction::Back), m);
    let place = match s.choice_place() {
        Some(nova_brain::kit::skills::Place::Project) => w::to_project(),
        _ => w::to_mine(),
    };
    let st = b.ts(13.0, 500, b.text1());
    let origin = app.projects.kit.form.text(Field::SkillSource).trim().to_string();
    let text = format!("{} → {place}", w::choose(&origin));
    b.line(a.x + bw + 12.0, y, Size::S.height(), m.ellipsize(&text, a.w - bw - 12.0, &st), st);
    let y = y + Size::S.height() + 12.0;
    let mut scroll = app.projects.kit.scroll;
    scrolled(b, &mut scroll, a, y, found.len(), &mut |b, i, at| {
        let f = &found[i];
        b.frost("kp-row", at, 14.0);
        mark(b, at, Icon::Spark, false);
        let go = Button::new(w::install(), Size::S).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(busy);
        let right = at.x + at.w - 12.0 - go.width(m);
        b.button("kp-skill-choose", right, at.y + (at.h - Size::S.height()) / 2.0, go, act(SkillAction::Choose(i)), m);
        lines(b, at, (right - 12.0 - at.x - 42.0).max(40.0), &f.name, "", &f.about, false, m);
    });
    app.projects.kit.scroll = scroll;
}
