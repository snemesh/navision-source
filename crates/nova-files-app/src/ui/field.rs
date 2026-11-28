// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A one-line text field: its text scrolled to show the caret, the
//! selection lit under it and the caret, measured for the pointer
//! (`crate::field::FieldView`). The search field and a new name being
//! typed are drawn with it.

use super::F;
use crate::field::CARET;
use nova_anim::RectF;
use nova_app::Measure;
use nova_files::{Field, FilesApp, Focus, View};
use nova_paint::{PlateStyle, TextStyle};
use std::{
    ops::Range,
    path::{Path, PathBuf},
};

/// A field's text as it shows this frame: with the input method's preedit
/// at the caret while it composes, measured at every place a caret can
/// stand.
pub(super) struct Shown {
    text: String,
    caret: usize,
    selection: Option<Range<usize>>,
    /// The field's own text: no preedit in it.
    own: bool,
    /// (byte, x from the text's start) for every place between letters.
    stops: Vec<(usize, f32)>,
}

impl Shown {
    pub(super) fn new(field: &Field, preedit: &str, st: &TextStyle, m: &mut dyn Measure) -> Self {
        let (text, caret, selection, own) = if preedit.is_empty() {
            (field.text().to_owned(), field.caret(), field.selection(), true)
        } else {
            let (before, after) = field.text().split_at(field.caret());
            (format!("{before}{preedit}{after}"), field.caret() + preedit.len(), None, false)
        };
        // One shaping of the line gives every place between letters.
        let stops = m.caret_stops(&text, st);
        Self { text, caret, selection, own, stops }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub(super) fn width(&self) -> f32 {
        self.stops.last().map_or(0.0, |s| s.1)
    }

    fn x(&self, at: usize) -> f32 {
        self.stops.iter().rev().find(|s| s.0 <= at).map_or(0.0, |s| s.1)
    }

    /// Draw it in the box `r` (one line `r.h` high) as field `which`; the
    /// selection and the caret only while it has the keys (`focused`).
    pub(super) fn draw(self, f: &mut F, which: Focus, r: RectF, st: TextStyle, focused: bool) {
        let scroll = f.views.get_mut(which).follow(self.x(self.caret), self.width(), r.w, focused);
        let line_h = st.size * 1.3;
        let (top, h) = (r.y + (r.h - line_h - 4.0) / 2.0, line_h + 4.0);
        if let Some(sel) = self.selection.clone().filter(|_| focused) {
            let (x0, x1) = ((self.x(sel.start) - scroll).max(0.0), (self.x(sel.end) - scroll).min(r.w));
            // Selected text lies on the accent, as on macOS.
            let c = f.accent[1].with_alpha(if f.dark { 0.42 } else { 0.28 });
            f.plate("selection", RectF::new(r.x + x0, top, (x1 - x0).max(0.0), h), PlateStyle::fill(2.0, c, c));
        }
        // The letters wholly inside the box.
        let first = self.stops.iter().position(|s| s.1 >= scroll - 0.5).unwrap_or(0);
        let last = self.stops.iter().rposition(|s| s.1 <= scroll + r.w + 0.5).unwrap_or(first).max(first);
        let (a, z) = (self.stops[first], self.stops[last]);
        if z.0 > a.0 {
            f.line(r.x + a.1 - scroll, r.y, r.h, self.text[a.0..z.0].to_owned(), st);
        }
        // As on macOS, a selection stands in for the caret.
        if focused && self.selection.is_none() {
            let c = f.accent[0];
            f.plate("caret", RectF::new(r.x + self.x(self.caret) - scroll, top + 2.0, CARET, h - 4.0), PlateStyle::fill(CARET / 2.0, c, c));
        }
        let drawn = self.own.then_some(self.text);
        f.views.get_mut(which).laid(self.stops, drawn, r.x - scroll);
    }
}

/// The new name being typed over an item of pane `pane`, measured, until
/// the item it is for takes it ([`Renaming::take_for`]).
pub(super) struct Renaming(Option<(PathBuf, Shown)>);

impl Renaming {
    pub(super) fn new(f: &F, app: &FilesApp, pane: usize, st: &TextStyle, m: &mut dyn Measure) -> Self {
        // A rename is for the pane commands go to: the active one of two.
        let ours = if app.view == View::Dual { app.active == pane } else { pane == 0 };
        let field = app.rename().filter(|_| ours);
        Self(field.zip(app.rename_target()).map(|(field, e)| (e.path.clone(), Shown::new(field, f.preedit, st, m))))
    }

    /// The field, when `path` is the item being renamed.
    pub(super) fn take_for(&mut self, path: &Path) -> Option<Shown> {
        self.0.take_if(|(p, _)| p == path).map(|(_, shown)| shown)
    }
}

/// The new name being typed, in a pill over an item's name: its text from
/// `x` on the line `y..y + 18`, at most `max` wide. Returns the pill, for
/// the caller to make clickable over the item.
pub(super) fn rename_pill(f: &mut F, shown: Shown, x: f32, y: f32, max: f32, st: TextStyle) -> RectF {
    name_pill(f, Focus::Rename, shown, (x, y), max, st)
}

/// A name being typed in field `which` (a new name, a tag's name), in a
/// pill whose text starts at `at` on an 18 px line.
pub(super) fn name_pill(f: &mut F, which: Focus, shown: Shown, at: (f32, f32), max: f32, st: TextStyle) -> RectF {
    let (x, y) = at;
    let w = shown.width().min(max) + CARET;
    let pill = RectF::new(x - 7.0, y, w + 14.0, 18.0);
    f.field_glass("rename", pill, 6.0, true);
    shown.draw(f, which, RectF::new(x, y, w, 18.0), st, true);
    f.field = Some(pill);
    pill
}

#[cfg(test)]
mod tests {
    use super::super::{files_body, Body, FileAction};
    use crate::field::FieldViews;
    use nova_app::{Measure, Prim};
    use nova_files::{FilesApp, Focus};
    use nova_paint::TextStyle;
    use nova_theme::{Mode, Theme};

    struct Mono;
    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    const LONG: &str = "a very long search query that does not fit";

    /// The search field's text box, the part of the query drawn and where it
    /// starts, and the caret.
    fn search(app: &mut FilesApp, views: &mut FieldViews) -> ((f32, f32), (f32, String), Option<nova_anim::RectF>) {
        let theme = Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap();
        let Body { prims, hits, .. } = files_body(app, views, (1200.0, 700.0), None, &theme, Mode::Light, "", &[], &mut Default::default(), &mut Mono);
        let r = hits.iter().find(|h| h.action == FileAction::Field(Focus::Search)).unwrap().rect;
        let text = prims.iter().find_map(|p| match p {
            Prim::Text { pos, text, .. } if text.len() > 10 && LONG.contains(text.as_str()) => Some((pos.0, text.clone())),
            _ => None,
        });
        let caret = prims.iter().find_map(|p| match p {
            Prim::Plate { id, rect, .. } if id.contains("caret") => Some(*rect),
            _ => None,
        });
        ((r.x + 30.0, r.w - 30.0 - 12.0), text.expect("the query is drawn"), caret)
    }

    #[test]
    fn a_long_query_scrolls_to_show_the_caret() {
        let home = std::env::temp_dir().join(format!("nova-files-field-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let mut app = FilesApp::new(&home);
        app.wait_idle();
        let mut views = FieldViews::default();
        app.set_query(LONG);
        let ((x, _), (at, text), caret) = search(&mut app, &mut views);
        assert!(caret.is_none() && LONG.starts_with(&text) && at == x, "without the keys: its start, no caret");
        app.focus_search();
        app.edit_field(|f| f.deselect());
        let ((x, w), (at, text), caret) = search(&mut app, &mut views);
        assert!(text.len() < LONG.len() && LONG.ends_with(&text), "the end shows, where the caret is: {text}");
        assert!(at >= x - 0.5, "nothing drawn left of the box");
        let caret = caret.expect("a caret");
        assert!(caret.x >= x && caret.x + caret.w <= x + w + 0.5, "the caret is inside the box");
        app.edit_field(|f| f.place(0, false));
        let (_, (at, text), _) = search(&mut app, &mut views);
        assert!(LONG.starts_with(&text) && at == x, "⌘← scrolls back to the start");
        std::fs::remove_dir_all(home).unwrap();
    }

    /// Counts what drawing asks of the measurer.
    #[derive(Default)]
    struct Counting {
        widths: usize,
        stops: usize,
    }
    impl Measure for Counting {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            self.widths += 1;
            Mono.text_width(text, style)
        }
        fn caret_stops(&mut self, text: &str, style: &TextStyle) -> Vec<(usize, f32)> {
            self.stops += 1;
            nova_edit::grapheme::boundaries(text).map(|i| (i, Mono.text_width(&text[..i], style))).collect()
        }
    }

    #[test]
    fn a_long_field_is_measured_once_between_letters() {
        let text = "👍🏽 и\u{306}од ".repeat(500);
        let field = nova_files::Field::new(&text);
        let st = TextStyle { size: 13.0, weight: 400, color: nova_theme::Color::rgba(0.0, 0.0, 0.0, 1.0), mono: false, read: 0, tracking: 0.0, italic: false };
        let mut m = Counting::default();
        let shown = super::Shown::new(&field, "", &st, &mut m);
        assert_eq!((m.stops, m.widths), (1, 0), "one shaping, no width per start of the text");
        assert_eq!(shown.stops.len(), 500 * 6 + 1, "a place between every two letters");
        assert!(shown.stops.iter().all(|s| text.is_char_boundary(s.0)));
    }
}
