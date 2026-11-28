// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sidebar's top: «Новая сессия» on a raised tile (⌘N), «Поиск» (⌘K)
//! — a field while the search is open — «Задачи» (with how many wait
//! for the user and work), «Настроить» and «Новый проект»; the one under
//! the pointer is lit.

use crate::words::side as w;
use super::rows::lift;
use super::{BrainAction, ROW};
use crate::ui::B;
use nova_anim::RectF;
use nova_app::Measure;
use nova_brain::BrainApp;
use nova_paint::{Icon, PlateStyle};
use nova_theme::Color;

/// Draw the top in `r` (the sidebar inset); returns where it ends.
pub(super) fn top(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) -> f32 {
    let mut y = r.y + 8.0;
    let new = RectF::new(r.x, y, r.w, ROW);
    let solid = if b.dark { Color::hex(0x282A44).with_alpha(0.90) } else { Color::WHITE.with_alpha(0.84) };
    lift(b, "side-new", new, solid);
    item(b, new, Icon::Plus, b.theme.accent.nova, w::new_session(), 500, Some(&*nova_app::keys::caption("⌘N")), m);
    b.hit(new, BrainAction::NewChat);
    y += ROW + 1.0;
    let search = RectF::new(r.x, y, r.w, ROW);
    match &app.search {
        Some(s) => field(b, s.field.text(), s.field.caret(), search, m),
        None => {
            super::lit(b, "side-search-lit", search);
            item(b, search, Icon::Search, b.text2(), w::search(), 400, Some(&*nova_app::keys::caption("⌘K")), m)
        }
    }
    b.hit(search, BrainAction::Search);
    y += ROW + 1.0;
    let dispatcher = RectF::new(r.x, y, r.w, ROW);
    // Lit as the open chat's row while its page is shown.
    let shown = app.tasks_page_open();
    if shown {
        super::open(b, "side-dispatcher-open", dispatcher);
    } else {
        super::lit(b, "side-dispatcher-lit", dispatcher);
    }
    item(b, dispatcher, Icon::Clock, b.text2(), w::tasks(), if shown { 600 } else { 400 }, None, m);
    counts(b, app, dispatcher, m);
    b.hit(dispatcher, BrainAction::Dispatcher);
    y += ROW + 1.0;
    let kit = RectF::new(r.x, y, r.w, ROW);
    let shown = app.kit_open();
    if shown {
        super::open(b, "side-kit-open", kit);
    } else {
        super::lit(b, "side-kit-lit", kit);
    }
    item(b, kit, Icon::Gear, b.text2(), crate::words::kit::kit(), if shown { 600 } else { 400 }, None, m);
    b.hit(kit, BrainAction::Kit(crate::ui::KitAction::Show));
    y += ROW + 1.0;
    let project = RectF::new(r.x, y, r.w, ROW);
    super::lit(b, "side-project-lit", project);
    item(b, project, Icon::Folder, b.text2(), crate::words::side::new_project(), 400, None, m);
    b.hit(project, BrainAction::Project(crate::ui::ProjectAction::New));
    y + ROW + 4.0
}

/// «Задачи»'s right side: how much work waits for the user (amber) and
/// how much works, of all the sessions; nothing when none.
fn counts(b: &mut B, app: &BrainApp, r: RectF, m: &mut dyn Measure) {
    let (waiting, working) = app.sessions.iter().filter(|s| s.role != nova_brain::Role::Dispatcher).fold((0, 0), |(w, k), s| match s.state {
        // A card, or a question its turn ended with in words (#1280).
        _ if s.waits_for_user() => (w + 1, k),
        nova_brain::State::Working => (w, k + 1),
        _ => (w, k),
    });
    let mut right = r.x + r.w - 10.0;
    use crate::words::transcript as t;
    for (n, word, color) in [(working, t::working(), b.p.text_tertiary), (waiting, t::waiting(), b.theme.accent.warning)] {
        if n == 0 {
            continue;
        }
        let text = format!("{n} {word}");
        let st = b.ts(11.5, 500, color);
        let w = m.text_width(&text, &st);
        b.line(right - w, r.y, r.h, text, st);
        right -= w + 8.0;
    }
}

/// An item of the top: its icon, its label and the keys that do it.
#[allow(clippy::too_many_arguments)] // a drawing step: where, what it shows and the measure; each is used once
fn item(b: &mut B, r: RectF, icon: Icon, tint: Color, label: &str, weight: u16, keys: Option<&str>, m: &mut dyn Measure) {
    b.icon(RectF::new(r.x + 10.0, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0), icon, tint);
    let st = b.ts(14.0, weight, b.text1());
    b.line(r.x + 36.0, r.y, r.h, label, st);
    if let Some(keys) = keys {
        let ks = b.ts(11.0, 400, b.p.text_tertiary);
        let w = m.text_width(keys, &ks);
        b.line(r.x + r.w - 10.0 - w, r.y, r.h, keys, ks);
    }
}

/// The open search: what is typed, its caret, and × to close it.
fn field(b: &mut B, text: &str, caret: usize, r: RectF, m: &mut dyn Measure) {
    let tint = b.p.hover;
    b.plate("side-search", r, PlateStyle { ring: b.p.hair_soft, ..PlateStyle::fill(8.0, tint, tint) });
    b.icon(RectF::new(r.x + 10.0, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0), Icon::Search, b.text2());
    let x = r.x + 36.0;
    let max = r.w - 36.0 - 30.0;
    let st = b.ts(14.0, 400, b.text1());
    b.line(x, r.y, r.h, m.ellipsize(text, max, &st), st);
    let at = x + m.text_width(&text[..caret], &st).min(max);
    let c = b.theme.accent.nova;
    b.plate("side-caret", RectF::new(at, r.y + 8.0, 2.0, r.h - 16.0), PlateStyle::fill(1.0, c, c));
    let close = RectF::new(r.x + r.w - 26.0, r.y + (r.h - 20.0) / 2.0, 20.0, 20.0);
    b.icon(RectF::new(close.x + 4.0, close.y + 4.0, 12.0, 12.0), Icon::Close, b.text2());
}
