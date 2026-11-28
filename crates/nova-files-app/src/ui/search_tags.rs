// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Tags in the search, as Finder's: the tags the search is narrowed to
//! stand as chips at the start of its field (a click on one takes it
//! away), and while words are typed the tags whose names fit them are
//! offered under the field («Тег: Красный»), a click narrowing the search
//! to that tag wherever its files are.

use super::{FileAction, F};
use nova_anim::RectF;
use nova_app::Measure;
use nova_files::FilesApp;
use nova_paint::{Ids, PlateStyle};

/// A chip's height, the room inside it and between chips.
const CHIP_H: f32 = 22.0;
const CHIP_PAD: f32 = 7.0;
const CHIP_GAP: f32 = 4.0;
/// The dot in a chip.
const DOT: f32 = 9.0;
/// The chip's ✕ and the room before it.
const CLOSE: f32 = 13.0;
/// The suggestions under the field: a row's height and how many at most.
const ROW: f32 = 30.0;
const MAX_ROWS: usize = 6;

/// The chips from `x` on the field's line `s`, cut at `end`; returns where
/// the typed words start and each chip with its tag, for the caller to
/// make clickable over the field.
pub(super) fn chips(f: &mut F, app: &FilesApp, s: RectF, x: f32, end: f32, m: &mut dyn Measure) -> (f32, Vec<(RectF, String)>) {
    let mut out = Vec::new();
    let st = f.ts(12.5, 500, f.text1());
    let mut x = x;
    for name in app.search_tags() {
        let room = end - x;
        if room < 40.0 {
            break;
        }
        // Dot, name and the ✕ that takes the chip away.
        let words = m.ellipsize(name, (room - 2.0 * CHIP_PAD - DOT - 5.0 - CLOSE).max(0.0), &st);
        let w = 2.0 * CHIP_PAD + DOT + 5.0 + m.text_width(&words, &st) + CLOSE;
        let r = RectF::new(x, s.y + (s.h - CHIP_H) / 2.0, w, CHIP_H);
        let was = f.ids.item(Some(Ids::key(name)));
        let fill = f.accent[1].with_alpha(if f.dark { 0.30 } else { 0.14 });
        f.plate("search-chip", r, PlateStyle::fill(CHIP_H / 2.0 - 3.0, fill, fill));
        let dot = RectF::new(r.x + CHIP_PAD, r.y + (CHIP_H - DOT) / 2.0, DOT, DOT);
        super::sidebar::tag_dot(f, dot, app.tag_catalog().rgb(name));
        f.ids.item(was);
        f.line(dot.x + DOT + 5.0, r.y, CHIP_H, words, st);
        let x_at = RectF::new(r.x + r.w - CHIP_PAD - 8.0, r.y + (CHIP_H - 8.0) / 2.0, 8.0, 8.0);
        f.icon(x_at, nova_paint::Icon::Close, f.text2());
        out.push((r, name.clone()));
        x += w + CHIP_GAP;
    }
    (x, out)
}

/// The tags offered under the search field `s` for what is typed in it.
pub(super) fn suggestions(f: &mut F, app: &FilesApp, s: RectF, m: &mut dyn Measure) {
    let names = app.tags_matching(app.query().text());
    if names.is_empty() {
        return;
    }
    let shown = &names[..names.len().min(MAX_ROWS)];
    let pad = 6.0;
    let head = 24.0;
    let r = RectF::new(s.x, s.y + s.h + 6.0, s.w.max(220.0), head + shown.len() as f32 * ROW + 2.0 * pad);
    f.panel("search-tags", r, 14.0);
    f.hit(r, FileAction::Nothing);
    let small = f.ts(11.0, 600, f.text2());
    f.line(r.x + 14.0, r.y + pad, head, "Теги", small);
    let st = f.ts(13.0, 400, f.text1());
    let mut y = r.y + pad + head;
    for name in shown {
        let row = RectF::new(r.x + pad, y, r.w - 2.0 * pad, ROW);
        let was = f.ids.item(Some(Ids::key(name)));
        let dot = RectF::new(row.x + 8.0, row.y + (ROW - 10.0) / 2.0, 10.0, 10.0);
        super::sidebar::tag_dot(f, dot, app.tag_catalog().rgb(name));
        f.ids.item(was);
        let words = m.ellipsize(&format!("Тег: {name}"), row.w - 34.0, &st);
        f.line(row.x + 26.0, row.y, ROW, words, st);
        f.hit(row, FileAction::SearchTag(name.clone()));
        y += ROW;
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::body;
    use super::*;
    use std::fs;

    #[test]
    fn typing_offers_the_tags_that_fit_and_a_chosen_one_is_a_chip() {
        let d = std::env::temp_dir().join(format!("nova-files-ui-search-tags-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.focus_search();
        app.set_query("кра");
        let b = body(&mut app);
        let red = nova_files::tags::Hue::Red.name().to_owned();
        assert!(b.hits.iter().any(|h| h.action == FileAction::SearchTag(red.clone())), "«Тег: Красный» offered");
        app.search_tag(&red);
        app.wait_idle();
        let b = body(&mut app);
        assert!(b.hits.iter().any(|h| h.action == FileAction::DropSearchTag(red.clone())), "the chip in the field");
        assert!(!b.hits.iter().any(|h| matches!(h.action, FileAction::SearchTag(_))), "nothing typed: nothing offered");
        app.drop_search_tag(&red);
        assert!(app.search_tags().is_empty());
        assert_eq!(app.place, nova_files::Place::Dir, "back where the search started");
        fs::remove_dir_all(d).unwrap();
    }
}
