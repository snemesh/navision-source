// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Теги» of «Свойства», as Finder's inspector has them: a field of chips,
//! the tags of what it is about, each taken off with its ✕, and the words
//! of a new tag typed after them (Enter puts it on, ⌫ in the empty field
//! takes the last chip off).

use super::field::Shown;
use super::{FileAction, F};
use nova_anim::RectF;
use nova_app::Measure;
use nova_files::{FilesApp, Focus, TagFor};
use nova_paint::{Icon, Ids, PlateStyle};

/// The label's line above the field, a line of chips, the room in the field.
const LABEL: f32 = 26.0;
const LINE: f32 = 26.0;
const PAD: f32 = 4.0;
const CHIP_H: f32 = 22.0;
const DOT: f32 = 9.0;
/// The least room kept after the chips on their last line for typing.
const TYPING: f32 = 80.0;

/// Where the chips of `tags` stand in a field `w` wide, as Finder's token
/// field: in lines, a chip that does not fit going to the next; with the
/// x where typing starts on the last line and the lines' count.
/// A chip as laid out: its words, x in the field, line and width.
type Chip = (String, f32, usize, f32);

fn layout(f: &F, tags: &[String], w: f32, m: &mut dyn Measure) -> (Vec<Chip>, f32, usize) {
    let st = f.ts(12.5, 500, f.text1());
    let (mut x, mut line) = (6.0, 0);
    let mut out = Vec::new();
    for name in tags {
        let words = m.ellipsize(name, (w - 60.0).max(40.0), &st);
        let cw = 7.0 + DOT + 5.0 + m.text_width(&words, &st) + 6.0 + 12.0 + 6.0;
        if x > 6.0 && x + cw > w - 8.0 {
            (x, line) = (6.0, line + 1);
        }
        out.push((words, x, line, cw));
        x += cw + 4.0;
    }
    if x + TYPING > w - 8.0 && !tags.is_empty() {
        (x, line) = (6.0, line + 1);
    }
    (out, x, line + 1)
}

/// The block's height for `w`: the label, then the field with its lines.
pub(super) fn height(f: &F, app: &FilesApp, w: f32, m: &mut dyn Measure) -> f32 {
    let (_, _, lines) = layout(f, &app.props_tags(), w - 16.0, m);
    LABEL + lines as f32 * LINE + 2.0 * PAD + 6.0
}

/// The block at `(x, y)`, `w` wide.
pub(super) fn block(f: &mut F, app: &FilesApp, (x, y, w): (f32, f32, f32), m: &mut dyn Measure) {
    let label = f.ts(12.0, 600, f.text2());
    f.line(x + 16.0, y + 4.0, 20.0, "Теги", label);
    let tags = app.props_tags();
    let (chips, typing_x, lines) = layout(f, &tags, w - 16.0, m);
    let field = RectF::new(x + 8.0, y + LABEL, w - 16.0, lines as f32 * LINE + 2.0 * PAD);
    let typing = app.tag_field_for() == Some(&TagFor::Add);
    f.field_glass("props-tags", field, 9.0, typing);
    // A click anywhere in it gives it the keys; the chips' ✕ lie on top.
    f.hit(field, FileAction::Field(Focus::Tag));
    let st = f.ts(12.5, 500, f.text1());
    let line_y = |l: usize| field.y + PAD + l as f32 * LINE;
    let mut closes = Vec::new();
    for ((words, cx, line, cw), name) in chips.into_iter().zip(&tags) {
        let r = RectF::new(field.x + cx, line_y(line) + (LINE - CHIP_H) / 2.0, cw, CHIP_H);
        let was = f.ids.item(Some(Ids::key(name)));
        let fill = f.accent[1].with_alpha(if f.dark { 0.30 } else { 0.14 });
        f.plate("tag-chip", r, PlateStyle::fill(CHIP_H / 2.0 - 3.0, fill, fill));
        super::sidebar::tag_dot(f, RectF::new(r.x + 7.0, r.y + (CHIP_H - DOT) / 2.0, DOT, DOT), app.tag_catalog().rgb(name));
        f.ids.item(was);
        f.line(r.x + 7.0 + DOT + 5.0, r.y, CHIP_H, words, st);
        let x_box = RectF::new(r.x + r.w - 6.0 - 12.0, r.y + (CHIP_H - 12.0) / 2.0, 12.0, 12.0);
        f.icon(RectF::new(x_box.x + 2.0, x_box.y + 2.0, 8.0, 8.0), Icon::Close, f.text2());
        closes.push((RectF::new(x_box.x - 4.0, r.y, x_box.w + 8.0, r.h), name.clone()));
    }
    let text = RectF::new(field.x + typing_x, line_y(lines - 1), (field.w - typing_x - 8.0).max(0.0), LINE);
    match app.field(Focus::Tag).filter(|_| typing) {
        Some(typed) => {
            let shown = Shown::new(typed, f.preedit, &st, m);
            let empty = shown.is_empty();
            shown.draw(f, Focus::Tag, text, st, true);
            if empty && f.preedit.is_empty() && tags.is_empty() {
                hint(f, text, "Добавить тег", m);
            }
            f.field = Some(field);
        }
        None if tags.is_empty() => hint(f, text, "Добавить тег", m),
        None => {}
    }
    for (r, name) in closes {
        f.hit(r, FileAction::PropsUntag(name));
    }
}

fn hint(f: &mut F, r: RectF, words: &str, m: &mut dyn Measure) {
    let st = f.ts(12.5, 400, f.text2());
    f.line(r.x, r.y, r.h, m.ellipsize(words, r.w, &st), st);
}

#[cfg(test)]
mod tests {
    use super::super::tests::body;
    use super::*;
    use std::fs;

    #[test]
    fn the_inspector_shows_the_tags_and_a_field_for_more() {
        let d = std::env::temp_dir().join(format!("nova-files-ui-props-tags-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("a.txt"), "a").unwrap();
        if nova_files::tags::attr::write(&d.join("a.txt"), &["Красный".into(), "Отпуск в горах".into(), "Работа".into(), "Клиенты".into()]).is_err() {
            eprintln!("skipped: the temp disk keeps no user attributes");
            return;
        }
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.panes[0].select_only(0);
        app.open_props();
        app.wait_idle();
        let b = body(&mut app);
        let chips = b.hits.iter().filter(|h| matches!(h.action, FileAction::PropsUntag(_))).count();
        assert_eq!(chips, 4, "every tag shows, the chips going on to the next line");
        assert!(b.hits.iter().any(|h| h.action == FileAction::Field(Focus::Tag)), "the field");
        app.start_tag_add();
        assert_eq!(app.focus(), Some(Focus::Tag));
        assert!(app.props().is_some(), "«Свойства» stay open while a tag is typed");
        fs::remove_dir_all(d).unwrap();
    }
}
