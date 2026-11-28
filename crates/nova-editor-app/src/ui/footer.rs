// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The footer: where the caret is (and how much is selected) at the left,
//! or a message — a save that failed, a save under way, why the file is
//! read-only; the file's language, indent and line ends at the right.

use super::D;
use crate::doc::{Doc, State};
use nova_anim::RectF;
use nova_app::Measure;

const X: f32 = 16.0;

pub(super) fn footer(d: &mut D, doc: Option<&Doc>, toast: Option<(&str, bool)>, r: RectF, m: &mut dyn Measure) {
    d.rule(r.x, r.y, r.w);
    let Some(doc) = doc.filter(|doc| doc.state == State::Ready) else {
        if let Some((t, error)) = toast {
            let st = d.ts(11.5, 500, if error { d.theme.accent.danger } else { d.ink2() });
            d.line(r.x + X, r.y, r.h, t.to_string(), st);
        }
        return;
    };
    let st = d.ts(11.5, 500, d.ink2());
    let right = format!("{} · {} · {} · UTF-8", doc.lang.map_or("Текст", |l| l.name()), doc.indent.label(), doc.eol.label());
    let rw = m.text_width(&right, &st);
    d.line(r.x + r.w - X - rw, r.y, r.h, right, st);
    let room = (r.w - 3.0 * X - rw).max(0.0);
    let (left, color) = match (toast, doc.saving, &doc.read_only) {
        (Some((t, error)), ..) => (t.to_string(), if error { d.theme.accent.danger } else { d.ink2() }),
        (None, Some(_), _) => ("Сохраняю…".to_string(), d.ink2()),
        (None, None, Some(why)) => (why.clone(), d.theme.accent.warning),
        (None, None, None) => (place(doc), d.ink2()),
    };
    let st = d.ts(11.5, 500, color);
    let left = m.ellipsize(&left, room, &st);
    d.line(r.x + X, r.y, r.h, left, st);
}

/// «Строка 12, столбец 5», and how much is selected.
fn place(doc: &Doc) -> String {
    let (line, col) = doc.line_col(doc.buf.caret());
    let mut s = format!("Строка {line}, столбец {col}");
    if let Some(sel) = doc.buf.selection() {
        let chars = doc.buf.rope().byte_slice(sel.clone()).len_chars();
        let lines = doc.buf.line_of(sel.end) - doc.buf.line_of(sel.start);
        s += &if lines > 0 { format!(" · выделено {chars} симв., {} стр.", lines + 1) } else { format!(" · выделено {chars} симв.") };
    }
    if doc.new_file {
        s += " · новый файл";
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_place_and_the_selection_in_words() {
        let mut doc = Doc::loading(1, "/p/a.txt".into(), None);
        doc.loaded_bytes("один\nдва три".as_bytes());
        doc.buf.place(doc.buf.len(), false);
        assert_eq!(place(&doc), "Строка 2, столбец 8");
        doc.buf.select_all();
        assert_eq!(place(&doc), "Строка 2, столбец 8 · выделено 12 симв., 2 стр.");
        let mut new = Doc::loading(2, "/p/new.md".into(), None);
        new.loaded(None);
        assert_eq!(place(&new), "Строка 1, столбец 1 · новый файл");
    }
}
