// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The content views (`.figrid`, `.flist`, `.fdual`): icons, list and dual
//! panes, each kept scrolled to the keyboard cursor; the columns view is
//! `columns`.

use super::thumb;
use super::bars::crumbs;
use super::field::{rename_pill, Renaming};
use super::list_cols::list_columns;
use super::rows::{shows, visible_rows, Grid};
use super::text::filename_lines;
use super::{tag_dots, center, g, kind_name, modified, FileAction, Places, F};
use crate::field::CARET;
use nova_app::Measure;
use nova_anim::RectF;
use nova_files::{FilesApp, Focus, Place, SortBy};
use nova_paint::{accent, Icon, Ids, PlateStyle, TextStyle};
use nova_theme::Color;
use std::ops::RangeInclusive;


/// Empty state (`.fempty`).
fn empty(f: &mut F, r: RectF, title: &str, sub: &str, icon: Icon, m: &mut dyn Measure) {
    let cy = r.y + r.h / 2.0;
    let total = 44.0 + 6.0 + 6.0 + 20.0 + 6.0 + 18.0;
    let top = cy - total / 2.0;
    let c = f.text2();
    let disc = RectF::new(r.x + (r.w - 44.0) / 2.0, top, 44.0, 44.0);
    f.well("empty", disc, 22.0);
    f.glyph(disc, icon, c, 18.0);
    let bt = f.ts(15.0, 500, f.text1());
    let w = m.text_width(title, &bt);
    f.line(r.x + (r.w - w) / 2.0, top + 56.0, 20.0, title, bt);
    let st = f.ts(13.0, 400, f.text2());
    let w = m.text_width(sub, &st);
    f.line(r.x + (r.w - w) / 2.0, top + 82.0, 18.0, sub, st);
}

fn empty_for(f: &mut F, app: &FilesApp, r: RectF, m: &mut dyn Measure) {
    let trash = app.place == Place::Trash;
    if let Some(since) = app.panes[0].loading {
        // A quick folder arrives before anyone notices; say so only when slow.
        if since.elapsed() >= std::time::Duration::from_millis(300) {
            empty(f, r, "Читаю папку…", "", Icon::Search, m);
        }
        return;
    }
    let (title, sub) = if trash {
        ("Корзина пуста", "Перетащите сюда файлы")
    } else if !app.query().is_empty() {
        ("Ничего не найдено", "Попробуйте другое название")
    } else if let Some(err) = &app.panes[0].error {
        (err.as_str(), "")
    } else {
        ("Папка пуста", "Перетащите сюда файлы")
    };
    empty(f, r, title, sub, if trash { Icon::Trash } else { Icon::Search }, m);
}

/// Scroll that shows the span `top..bottom` (content coordinates) in a
/// view `view` high, moving as little as possible.
pub(super) fn reveal(scroll: f32, top: f32, bottom: f32, view: f32) -> f32 {
    if top < scroll {
        top
    } else if bottom > scroll + view {
        bottom - view
    } else {
        scroll
    }
}

/// While batches of a big folder come in, the first item on screen stays
/// where it was: the scroll that puts item `i` back (`top_of` gives its
/// top in content coordinates).
fn keep_top(app: &mut FilesApp, pane: usize, top_of: impl Fn(usize) -> f32) {
    if let Some((i, off)) = app.panes[pane].take_top_moved() {
        app.scroll[pane] = top_of(i) - off;
    }
}

/// Remember the first item drawn (`first`, at `top` in content
/// coordinates) for [`keep_top`]; at the very top nothing is kept, so new
/// items above show.
fn note_top(app: &mut FilesApp, pane: usize, first: Option<(usize, f32)>) {
    let scroll = app.scroll[pane];
    app.panes[pane].set_top(first.filter(|_| scroll > 0.5).map(|(i, top)| (i, top - scroll)));
}

/// The pane's items were drawn as the prims from `from` on, up to the
/// clip's end, scrolling `max` at most ([`Places::prims`]).
fn items_drawn(f: &mut F, from: usize, max: f32) {
    let to = f.out.len();
    if let Some(p) = f.places.last_mut() {
        (p.prims, p.max) = ((from as u32, to as u32), max);
    }
}

pub(super) fn icons_view(f: &mut F, app: &mut FilesApp, content: RectF, m: &mut dyn Measure) {
    let area = RectF::new(content.x, content.y, content.w, content.h - 8.0);
    f.hit(content, FileAction::Background { pane: 0 });
    let pane = app.panes[0].clone();
    if pane.is_empty() {
        empty_for(f, app, content, m);
        return;
    }
    let cols = (((area.w + g::CELL_GAP) / (g::CELL_MIN + g::CELL_GAP)).floor() as usize).max(1);
    app.grid_cols.set(cols);
    let cw = (area.w - g::CELL_GAP * (cols as f32 - 1.0)) / cols as f32;
    let label = f.ts(12.0, 400, f.text1());
    let label_max = cw - 12.0;
    // Row heights, laid out again only when the items or the width change.
    let grid = Grid::of(&pane, cols, label_max, &label, m);
    f.places.push(Places::grid(0, content, pane.len(), area.x, area.y, grid.clone()));
    // A row's top in content coordinates (as the scroll counts).
    let row_top = |r: usize| area.y - content.y + grid.top(r);
    keep_top(app, 0, |i| row_top(i / cols));
    if pane.reveal {
        if let Some(c) = pane.cursor() {
            let r = c / cols;
            app.scroll[0] = reveal(app.scroll[0], row_top(r), row_top(r) + grid.height(r), content.h);
        }
        app.panes[0].reveal = false;
    }
    app.scroll[0] = app.scroll[0].clamp(0.0, (grid.content_h() - area.h).max(0.0));
    let scroll = app.scroll[0] + app.over[0];
    // Only the rows on screen (and within the viewer's reach) are drawn,
    // and only they are looked at.
    let shift = area.y - content.y;
    let seen = grid.showing(scroll - shift, scroll + content.h - shift);
    note_top(app, 0, Some((seen.start * cols, row_top(seen.start))));
    let reach = nova_app::reach(content);
    let rows = grid.showing(scroll - shift + reach.y - content.y, scroll - shift + reach.y + reach.h - content.y);
    f.clip(Some(content));
    let from = f.out.len();
    let mut renaming = Renaming::new(f, app, 0, &label, m);
    let cut = app.cut_paths();
    for i in rows.start * cols..(rows.end * cols).min(pane.len()) {
        let (e, r, c) = (pane.item(i), i / cols, i % cols);
        // A cell's plates are named by its item (its path), wherever it is
        // drawn: a search or another order moves them, never renames them.
        f.ids.item(Some(Ids::key(&e.path)));
        let cell = RectF::new(area.x + c as f32 * (cw + g::CELL_GAP), content.y + row_top(r) - scroll, cw, grid.height(r));
        if !shows(cell.y, cell.h, reach) {
            continue;
        }
        let sel = pane.is_selected(i);
        if sel {
            // As Finder: a soft square behind the art, the name on accent.
            let c = if f.dark { Color::WHITE.with_alpha(0.10) } else { f.p.text.with_alpha(0.07) };
            let back = RectF::new(cell.x + (cw - g::ICON - 14.0) / 2.0, cell.y + 3.0, g::ICON + 14.0, g::ICON + 12.0);
            f.plate("cell-sel", back, PlateStyle::fill(10.0, c, c));
        }
        // Icon box 56 × 52, centered.
        thumb::art(f, app, e, cell.x + (cw - g::ICON) / 2.0, cell.y + 12.0 - 2.0, g::ICON);
        if cut.contains(&e.path) {
            f.veil(RectF::new(cell.x + (cw - g::ICON) / 2.0, cell.y + 10.0, g::ICON, g::ICON));
        }
        let ly = cell.y + 12.0 + 52.0 + 8.0;
        let mut field = None;
        let (mut label_w, mut label_h) = (0.0, 18.0);
        if let Some(shown) = renaming.take_for(&e.path) {
            let w = shown.width().min(label_max) + CARET;
            field = Some(rename_pill(f, shown, cell.x + (cw - w) / 2.0, ly, label_max, label));
        } else {
            // The tags' dots stand before the first line, as in Finder.
            let colors = f.catalog.colors(&e.tags);
            let dots = tag_dots::width(colors.len());
            let text_lines = filename_lines(app.shown_name(e), label_max - dots, &label, m);
            let line_w = |k: usize, l: &str, m: &mut dyn Measure| m.text_width(l, &label) + if k == 0 { dots } else { 0.0 };
            let tw = text_lines.iter().enumerate().map(|(k, l)| line_w(k, l, m)).fold(0.0, f32::max);
            (label_w, label_h) = (tw, text_lines.len() as f32 * 16.0 + 2.0);
            if sel {
                let pill = RectF::new(cell.x + (cw - tw - 12.0) / 2.0, ly, tw + 12.0, text_lines.len() as f32 * 16.0 + 2.0);
                // Accent glass under the name: its tint and label kept legible.
                let fill = accent::tinted(f.accent[1], &f.ground());
                f.plate("label-sel", pill, PlateStyle::fill(6.0, fill, fill));
            }
            let col = if sel { accent::label_on(f.accent[1], &f.ground()) } else { f.text1() };
            for (k, l) in text_lines.iter().enumerate() {
                let w = line_w(k, l, m);
                let x = cell.x + (cw - w) / 2.0;
                let top = ly + 1.0 + k as f32 * 16.0;
                if k == 0 && dots > 0.0 {
                    f.tag_dots(x, top + 8.0, &colors);
                }
                f.line(x + if k == 0 { dots } else { 0.0 }, top, 16.0, l.clone(), TextStyle { color: col, ..label });
            }
        }
        // The art and the name take the item's clicks; the rest of the cell
        // is the view's empty space, where a band may start.
        let art = RectF::new(cell.x + (cw - g::ICON - 14.0) / 2.0, cell.y + 3.0, g::ICON + 14.0, g::ICON + 12.0);
        let name_w = field.map_or_else(|| label_w.min(label_max) + 12.0, |p| p.w);
        let name = RectF::new(cell.x + (cw - name_w) / 2.0, ly, name_w, label_h);
        grid.remember(i, [art, name].map(|r| RectF::new(r.x - area.x, r.y - cell.y + grid.top(i / cols), r.w, r.h)));
        f.icon_hit(art, name, FileAction::Item { pane: 0, index: i, path: e.path.clone() });
        if let Some(pill) = field {
            f.hit(pill, FileAction::Field(Focus::Rename));
        }
    }
    items_drawn(f, from, (grid.content_h() - area.h).max(0.0));
    f.clip(None);
    f.ids.item(None);
}

pub(super) fn list_view(f: &mut F, app: &mut FilesApp, content: RectF, m: &mut dyn Measure) {
    let area = RectF::new(content.x, content.y, content.w, content.h - 8.0);
    f.hit(content, FileAction::Background { pane: 0 });
    let pane = app.panes[0].clone();
    if pane.is_empty() {
        empty_for(f, app, content, m);
        return;
    }
    // Columns: name | 128 modified | 76 size | 120 type; gap 12, padding 0 8
    // (the row's art on the footer's crumbs' edge); a narrower list loses
    // the type, the size and the date in that order (`list_cols`).
    // A tag's page gathers files from everywhere: the type's column says where each is.
    let tagged = !app.search_tags().is_empty();
    let mut cols = list_columns(area.x, area.w);
    if pane.sort().by == SortBy::Created {
        if let Some(date) = cols.iter_mut().find(|c| c.by == SortBy::Modified) {
            date.by = SortBy::Created;
            date.title = "Дата создания";
        }
    }
    for c in cols.iter_mut().filter(|c| tagged && c.by == SortBy::Kind) {
        c.title = "Где";
    }
    let name_w = cols[0].w;
    // Finder's column heads: plain words, hairlines between them, the
    // column in use darker with its arrow at its right end.
    let head = f.ts(11.5, 500, f.text2());
    let sort = pane.sort();
    let divider = f.text2().with_alpha(0.22);
    for (k, c) in cols.iter().enumerate() {
        // A click orders by the column; the one in use has its arrow.
        let st = if sort.by == c.by { f.ts(11.5, 600, f.text1()) } else { head };
        let arrow = sort.by == c.by && !(pane.is_virtual() && sort.is_natural());
        let words = m.ellipsize(c.title, c.w - if arrow { 14.0 } else { 0.0 }, &st);
        f.line(c.x, area.y, 26.0, words, st);
        if arrow {
            let ax = c.x + c.w - 12.0;
            f.icon(RectF::new(ax, area.y + 7.0, 12.0, 12.0), if sort.down { Icon::ChevronDown } else { Icon::ChevronUp }, f.text2());
        }
        if k > 0 {
            f.plate("head-div", RectF::new(c.x - 7.0, area.y + 6.0, 1.0, 14.0), PlateStyle::fill(0.5, divider, divider));
        }
        // The hit stays inside the list: the last column's ends at its edge.
        let right = (c.x + c.w + 6.0).min(area.x + area.w);
        f.hit(RectF::new(c.x - 6.0, area.y, right - (c.x - 6.0), 26.0), FileAction::SortBy(c.by));
    }
    f.rule("head-rule", area.x, area.y + 26.0, area.w);
    let rows_top = area.y + 26.0 + 4.0;
    let list_area = RectF::new(area.x, rows_top, area.w, area.y + area.h - rows_top);
    let total = pane.len() as f32 * (g::LIST_ROW + 2.0);
    f.places.push(Places::rows(0, list_area, pane.len(), RectF::new(area.x, rows_top, area.w, g::LIST_ROW), g::LIST_ROW + 2.0));
    keep_top(app, 0, |i| i as f32 * (g::LIST_ROW + 2.0));
    if pane.reveal {
        if let Some(c) = pane.cursor() {
            let top = c as f32 * (g::LIST_ROW + 2.0);
            app.scroll[0] = reveal(app.scroll[0], top, top + g::LIST_ROW, list_area.h);
        }
        app.panes[0].reveal = false;
    }
    app.scroll[0] = app.scroll[0].clamp(0.0, (total - list_area.h).max(0.0));
    let nm = f.ts(13.0, 400, f.text1());
    let rows = visible_rows(pane.len(), rows_top, g::LIST_ROW, 2.0, nova_app::reach(list_area), app.scroll[0] + app.over[0]);
    let seen = rows.iter().find(|&&(_, y)| shows(y, g::LIST_ROW, list_area));
    note_top(app, 0, seen.map(|&(i, _)| (i, i as f32 * (g::LIST_ROW + 2.0))));
    f.clip(Some(list_area));
    let from = f.out.len();
    let mut renaming = Renaming::new(f, app, 0, &nm, m);
    let cut = app.cut_paths();
    let drawn = rows.first().map_or(0, |&(i, _)| i)..=rows.last().map_or(0, |&(i, _)| i);
    for (i, y) in rows {
        let e = pane.item(i).clone();
        f.ids.item(Some(Ids::key(&e.path)));
        let row = RectF::new(area.x, y, area.w, g::LIST_ROW);
        let sel = pane.is_selected(i);
        if let Some(run) = selected_run(&pane, i, drawn.clone(), row, g::LIST_ROW + 2.0) {
            f.chosen("row-sel", run, 8.0);
        } else if !sel && i % 2 == 1 {
            let s = Color::WHITE.with_alpha(if f.dark { 0.03 } else { 0.16 });
            f.plate("stripe", row, PlateStyle::fill(8.0, s, s));
        }
        let art = (g::LIST_ROW - 20.0) / 2.0;
        thumb::art(f, app, &e, cols[0].x, y + art, 20.0);
        if cut.contains(&e.path) {
            f.veil(RectF::new(cols[0].x, y + art, 20.0, 20.0));
        }
        let mut field = None;
        let name_end;
        if let Some(shown) = renaming.take_for(&e.path) {
            let pill = rename_pill(f, shown, cols[0].x + 30.0, y + (g::LIST_ROW - 18.0) / 2.0, name_w - 30.0 - 14.0, nm);
            name_end = pill.x + pill.w;
            field = Some(pill);
        } else {
            let colors = f.catalog.colors(&e.tags);
            let dots = tag_dots::width(colors.len());
            let words = m.ellipsize(app.shown_name(&e), name_w - 30.0 - dots, &nm);
            name_end = cols[0].x + 30.0 + dots + m.text_width(&words, &nm);
            if dots > 0.0 {
                f.tag_dots(cols[0].x + 30.0, y + g::LIST_ROW / 2.0, &colors);
            }
            f.line(cols[0].x + 30.0 + dots, y, g::LIST_ROW, words, nm);
        }
        let dim = f.ts(13.0, 400, if sel { f.text1() } else { f.text2() });
        for c in &cols[1..] {
            let words = match c.by {
                SortBy::Modified => modified(&e),
                SortBy::Created => super::entry::when(e.created, false),
                SortBy::Size => app.size_text(&e),
                _ if tagged => e.path.parent().map(|p| app.tilde(p)).unwrap_or_default(),
                _ => kind_name(&e).to_string(),
            };
            f.line(c.x, y, g::LIST_ROW, m.ellipsize(&words, c.w, &dim), dim);
        }
        item_row(f, 0, i, &e.path, row, name_end);
        if let Some(pill) = field {
            f.hit(pill, FileAction::Field(Focus::Rename));
        }
    }
    items_drawn(f, from, (total - list_area.h).max(0.0));
    f.clip(None);
    f.ids.item(None);
}

/// Selected rows next to each other are one plate, as in Finder: drawn
/// at the first of them on screen (row `i`, at `row`, rows `step` apart),
/// down to the last selected one; `drawn` are the rows on screen.
fn selected_run(pane: &nova_files::Pane, i: usize, drawn: RangeInclusive<usize>, row: RectF, step: f32) -> Option<RectF> {
    let starts = pane.is_selected(i) && (i == *drawn.start() || !pane.is_selected(i - 1));
    if !starts {
        return None;
    }
    let end = (i..=*drawn.end()).take_while(|&j| pane.is_selected(j)).last().unwrap_or(i);
    Some(RectF::new(row.x, row.y, row.w, row.h + (end - i) as f32 * step))
}

/// A row's hits: up to the end of its name (`name_end`) the item's, past
/// it the row's blank part, where a band may start.
fn item_row(f: &mut F, pane: usize, index: usize, path: &std::path::Path, row: RectF, name_end: f32) {
    let split = (name_end + 8.0).clamp(row.x, row.x + row.w);
    f.hit(RectF::new(row.x, row.y, split - row.x, row.h), FileAction::Item { pane, index, path: path.to_owned() });
    if split < row.x + row.w {
        f.hit(RectF::new(split, row.y, row.x + row.w - split, row.h), FileAction::Blank { pane, index, path: path.to_owned() });
    }
}

pub(super) fn dual_view(f: &mut F, app: &mut FilesApp, content: RectF, m: &mut dyn Measure) {
    let area = RectF::new(content.x, content.y, content.w, content.h - 8.0);
    let stack = content.w < 620.0;
    let rects = if stack {
        let h = (area.h - 10.0) / 2.0;
        [RectF::new(area.x, area.y, area.w, h), RectF::new(area.x, area.y + h + 10.0, area.w, h)]
    } else {
        let w = (area.w - 10.0) / 2.0;
        [RectF::new(area.x, area.y, w, area.h), RectF::new(area.x + w + 10.0, area.y, w, area.h)]
    };
    for (pi, r) in rects.into_iter().enumerate() {
        let on = pi == app.active;
        f.sheet("pane", r, 14.0, on);
        f.hit(r, FileAction::Background { pane: pi });
        let pane = app.panes[pi].clone();
        // Header: crumbs and "N об.", padding 8 10 4.
        let cnt = format!("{} об.", pane.len());
        let st = f.ts(12.0, 400, f.text2());
        let cw = m.text_width(&cnt, &st);
        f.line(r.x + r.w - 10.0 - cw, r.y + 8.0, 24.0, cnt, st);
        crumbs(f, app, pi, r.x + 10.0, r.y + 8.0, r.w - 30.0 - cw, m);
        let rows = RectF::new(r.x + 6.0, r.y + 36.0 + 4.0, r.w - 12.0, r.h - 36.0 - 4.0 - 8.0);
        let mut y = rows.y;
        if pane.cwd.parent().is_some() {
            let row = RectF::new(rows.x, y, rows.w, g::ROW36);
            f.icon(RectF::new(row.x + 8.0 + 5.0, y + 11.0, 14.0, 14.0), Icon::ChevLeft, f.text2());
            let t = f.ts(13.0, 400, f.text2());
            f.line(row.x + 42.0, y, g::ROW36, "На уровень выше", t);
            f.hit(row, FileAction::Up { pane: pi });
            y += g::ROW36;
        }
        if pane.is_empty() {
            let t = f.ts(13.0, 400, f.text2());
            let text = match (&pane.loading, &pane.error) {
                (Some(_), _) => "Читаю папку…",
                (None, Some(err)) => err.as_str(),
                (None, None) => "Папка пуста — перетащите сюда файлы",
            };
            center(f, rows, y + 20.0, text, t, m);
            continue;
        }
        let list_area = RectF::new(rows.x, y, rows.w, rows.y + rows.h - y);
        let total = pane.len() as f32 * g::ROW36;
        f.places.push(Places::rows(pi, list_area, pane.len(), RectF::new(rows.x, y, rows.w, g::ROW36), g::ROW36));
        keep_top(app, pi, |i| i as f32 * g::ROW36);
        if pane.reveal {
            if let Some(c) = pane.cursor() {
                let top = c as f32 * g::ROW36;
                app.scroll[pi] = reveal(app.scroll[pi], top, top + g::ROW36, list_area.h);
            }
            app.panes[pi].reveal = false;
        }
        app.scroll[pi] = app.scroll[pi].clamp(0.0, (total - list_area.h).max(0.0));
        let st = f.ts(13.0, 400, f.text1());
        let on_screen = visible_rows(pane.len(), y, g::ROW36, 0.0, nova_app::reach(list_area), app.scroll[pi] + app.over[pi]);
        let seen = on_screen.iter().find(|&&(_, ry)| shows(ry, g::ROW36, list_area));
        note_top(app, pi, seen.map(|&(i, _)| (i, i as f32 * g::ROW36)));
        f.clip(Some(list_area));
        let from = f.out.len();
        let mut renaming = Renaming::new(f, app, pi, &st, m);
        let drawn = on_screen.first().map_or(0, |&(i, _)| i)..=on_screen.last().map_or(0, |&(i, _)| i);
        for (i, ry) in on_screen {
            let e = pane.item(i).clone();
            f.ids.item(Some(Ids::key(&(pi, &e.path))));
            let row = RectF::new(rows.x, ry, rows.w, g::ROW36);
            if let Some(run) = selected_run(&pane, i, drawn.clone(), row, g::ROW36) {
                f.chosen("prw-sel", run, 8.0);
            }
            thumb::art(f, app, &e, row.x + 8.0, ry + 6.0, 24.0);
            let size = app.size_text(&e);
            let pm = f.ts(12.0, 400, f.text2());
            let sw = m.text_width(&size, &pm);
            f.line(row.x + row.w - 8.0 - sw, ry, g::ROW36, size, pm);
            let mut field = None;
            let name_end;
            if let Some(shown) = renaming.take_for(&e.path) {
                let pill = rename_pill(f, shown, row.x + 42.0, ry + 9.0, row.w - 50.0 - sw - 10.0 - 14.0, st);
                name_end = pill.x + pill.w;
                field = Some(pill);
            } else {
                let colors = f.catalog.colors(&e.tags);
                let dots = tag_dots::width(colors.len());
                let words = m.ellipsize(app.shown_name(&e), row.w - 50.0 - sw - 10.0 - dots, &st);
                name_end = row.x + 42.0 + dots + m.text_width(&words, &st);
                if dots > 0.0 {
                    f.tag_dots(row.x + 42.0, ry + g::ROW36 / 2.0, &colors);
                }
                f.line(row.x + 42.0 + dots, ry, g::ROW36, words, st);
            }
            item_row(f, pi, i, &e.path, row, name_end);
            if let Some(pill) = field {
                f.hit(pill, FileAction::Field(Focus::Rename));
            }
        }
        items_drawn(f, from, (total - list_area.h).max(0.0));
        f.clip(None);
        f.ids.item(None);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{body, body_at, many, theme, Mono};
    use super::*;
    use crate::field::FieldViews;
    use nova_files::View;
    use nova_app::{slide::Plates, Prim};
    use nova_paint::churn;
    use nova_theme::Mode;

    #[test]
    fn a_narrow_list_keeps_every_column_inside_the_window() {
        let d = many("narrow-list", 4);
        std::fs::write(d.join("план работ на третий квартал с подробной разбивкой по неделям.md"), "").unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.set_view(View::List);
        for w in [380.0, 420.0, 480.0, 560.0, 640.0, 900.0] {
            let b = super::super::files_body(&mut app, &mut FieldViews::default(), (w, 600.0), None, &theme(), Mode::Light, "", &[], &mut Plates::default(), &mut Mono);
            let mut m = Mono;
            for p in &b.prims {
                if let Prim::Text { pos, text, style } = p {
                    let right = pos.0 + m.text_width(text, style);
                    assert!(right <= w + 0.5, "{w}: «{text}» runs to {right}");
                }
            }
            let sorts: Vec<SortBy> = b.hits.iter().filter_map(|h| if let FileAction::SortBy(by) = h.action { Some(by) } else { None }).collect();
            assert!(sorts.contains(&SortBy::Name), "{w}: the name is always there: {sorts:?}");
            assert!(b.hits.iter().filter(|h| matches!(h.action, FileAction::SortBy(_))).all(|h| h.rect.x + h.rect.w <= w + 0.5), "{w}: heads inside");
            if w >= 900.0 {
                assert_eq!(sorts.len(), 4, "{w}: {sorts:?}");
            }
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn selected_rows_next_to_each_other_are_one_plate() {
        let d = many("runs", 8);
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        for (v, tag) in [(View::List, "-row-sel"), (View::Dual, "-prw-sel")] {
            app.set_view(v);
            app.click(0, 1, nova_files::Mods::default());
            app.click(0, 3, nova_files::Mods { shift: true, ..Default::default() });
            app.click(0, 5, nova_files::Mods { cmd: true, ..Default::default() });
            let plates: Vec<RectF> = body(&mut app).prims.iter().filter_map(|p| match p {
                Prim::Plate { id, rect, .. } if id.contains(tag) => Some(*rect),
                _ => None,
            }).collect();
            assert_eq!(plates.len(), 2, "{v:?}: rows 1–3 and row 5: {plates:?}");
            assert!(plates[0].h > 2.5 * plates[1].h, "{v:?}: the first spans three rows: {plates:?}");
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn selecting_an_item_draws_anew_only_what_belongs_to_it() {
        let d = many("ids", 12);
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        // Wide enough for a column of every folder of the test's temp path
        // and the preview a selected file opens: where they do not fit, the
        // columns slide to show the preview, rightly, and that is not this test.
        let wide = (4000.0, 700.0);
        for v in [View::Icons, View::List, View::Columns, View::Dual] {
            app.set_view(v);
            app.click_empty(0);
            let before = body_at(&mut app, wide).prims;
            // An even row: an odd one swaps its stripe for the selection.
            app.click(0, 4, nova_files::Mods::default());
            let after = body_at(&mut app, wide).prims;
            let path = app.pane().item(4).path.clone();
            let key = match v {
                View::Columns => Ids::key(&path),
                View::Dual => Ids::key(&(0usize, &path)),
                _ => Ids::key(&path),
            };
            let mine = format!("@{key:x}-");
            let other: Vec<String> = churn(&before, &after).into_iter().filter(|id| !id.contains(&mine)).collect();
            assert!(other.is_empty(), "{v:?}: {other:?}");
            let gone = churn(&after, &before);
            assert!(!gone.is_empty() && gone.iter().all(|id| id.contains(&mine)), "{v:?}: and back: {gone:?}");
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
