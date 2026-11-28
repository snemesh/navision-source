// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The columns view (`.fcols`): a column per folder from "/" or home down
//! to the current one, each drawing only its rows on screen. What a column
//! needs of all its items (which are shown, which row holds the folder
//! picked in it) and its fitted names are kept between frames and made
//! again only when its items, width or style change.

use super::thumb;
use super::field::{rename_pill, Renaming};
use super::rows::visible_rows;
use super::text::{style_key, StyleKey};
use super::views::reveal;
use super::{center, g, kind_name, FileAction, F};
use nova_app::Measure;
use nova_anim::RectF;
use nova_files::{Entry, FilesApp, Focus, Pane, Preview};
use nova_paint::{Icon, Ids, PlateStyle, TextStyle};
use std::{cell::RefCell, collections::HashMap, path::{Path, PathBuf}, sync::Arc};

/// Fitted names one column keeps; past this it starts over (a long scroll
/// through a big folder must not keep every name).
const NAMES_MAX: usize = 4096;

/// The items a column shows: a parent folder's listing as cached by the
/// window, or the current folder (the pane, filtered and sorted).
#[derive(Clone, Copy)]
enum Src<'a> {
    Parent(&'a [Entry], &'a [usize]),
    Current(&'a Pane),
}

impl<'a> Src<'a> {
    fn len(&self) -> usize {
        match self {
            Src::Parent(_, shown) => shown.len(),
            Src::Current(pane) => pane.len(),
        }
    }

    fn get(&self, i: usize) -> &'a Entry {
        match *self {
            Src::Parent(all, shown) => &all[shown[i]],
            Src::Current(pane) => pane.item(i),
        }
    }
}

/// What a column's rows were made from.
#[derive(Clone, PartialEq)]
enum Made {
    /// A parent's listing (its address; the listing itself is kept, so the
    /// address is not reused) with the hidden flag and the folder picked.
    Parent(usize, bool, Option<String>),
    /// The pane's revision.
    Current(u64),
}

impl Made {
    fn of(listing: Option<&Arc<Vec<Entry>>>, pane: &Pane, pick: &Option<String>) -> Made {
        match listing {
            Some(l) => Made::Parent(Arc::as_ptr(l) as usize, pane.show_hidden, pick.clone()),
            None => Made::Current(pane.revision()),
        }
    }
}

/// What a column needs of all its items, made once per change.
struct Layout {
    made: Made,
    /// A parent's listing, held so `made` stays its own.
    listing: Option<Arc<Vec<Entry>>>,
    /// A parent's shown items (hidden ones left out), as listing positions.
    shown: Vec<usize>,
    /// The row of the folder picked in a parent column.
    picked: Option<usize>,
}

impl Layout {
    /// The layout of a parent's `listing` (walked once) or of the pane.
    fn new(listing: Option<Arc<Vec<Entry>>>, pane: &Pane, pick: Option<String>) -> Layout {
        let made = Made::of(listing.as_ref(), pane, &pick);
        let Some(all) = listing else {
            return Layout { made, listing: None, shown: Vec::new(), picked: None };
        };
        let shown: Vec<usize> = (0..all.len()).filter(|&i| pane.show_hidden || !all[i].hidden).collect();
        let picked = shown.iter().position(|&i| is_pick(&all[i], pick.as_deref()));
        Layout { made, listing: Some(all), shown, picked }
    }

    fn src<'a>(&'a self, pane: &'a Pane) -> Src<'a> {
        match &self.listing {
            Some(all) => Src::Parent(all, &self.shown),
            None => Src::Current(pane),
        }
    }
}

/// A column's names fitted to its rows, by row; measured once per change.
#[derive(Default)]
struct Names {
    /// Row width and style the names were fitted for.
    fit: Option<(u32, StyleKey)>,
    /// By row: the room it was fitted to (a name with tag dots has less) and the name.
    names: HashMap<usize, (u32, String)>,
}

impl Names {
    /// Row `i`'s name fitted to `max` (which depends only on `row_w` and
    /// whether the item is a folder).
    fn get(&mut self, i: usize, e: &Entry, row_w: f32, max: f32, st: &TextStyle, m: &mut dyn Measure) -> String {
        let fit = Some((row_w.to_bits(), style_key(st)));
        if self.fit != fit || self.names.len() > NAMES_MAX {
            self.fit = fit;
            self.names.clear();
        }
        let fitted = self.names.get(&i).filter(|(w, _)| *w == max.to_bits()).map(|(_, n)| n.clone());
        fitted.unwrap_or_else(|| {
            let name = m.ellipsize(&e.name, max, st);
            self.names.insert(i, (max.to_bits(), name.clone()));
            name
        })
    }
}

/// One column, kept between frames.
struct Column {
    layout: Layout,
    names: Names,
}

/// The folder picked in a parent column: the next column shows it.
fn is_pick(e: &Entry, pick: Option<&str>) -> bool {
    e.is_dir() && pick == Some(e.name.as_str())
}

/// A row on screen: its position in the column, top and whether selected.
#[derive(Debug, PartialEq)]
struct Row {
    i: usize,
    y: f32,
    sel: bool,
}

/// The rows of `src` on screen in `inner` scrolled by `scroll`: only those
/// are looked at.
#[cfg(test)]
fn rows_on_screen(src: Src, pick: Option<&str>, selection: Option<&Pane>, inner: RectF, scroll: f32) -> Vec<Row> {
    rows_within(src, pick, selection, inner, inner, scroll)
}

/// The rows of `src` from the top of `inner` scrolled by `scroll` that
/// show in `area` (the view, or the viewer's reach around it).
fn rows_within(src: Src, pick: Option<&str>, selection: Option<&Pane>, inner: RectF, area: RectF, scroll: f32) -> Vec<Row> {
    visible_rows(src.len(), inner.y, g::ROW36, 0.0, area, scroll)
        .into_iter()
        .map(|(i, y)| Row { i, y, sel: is_pick(src.get(i), pick) || selection.is_some_and(|p| p.is_selected(i)) })
        .collect()
}

/// The columns kept between frames, by folder. A frame keeps the ones it
/// shows and drops the rest.
struct Columns(Vec<(PathBuf, Column)>);

impl Columns {
    /// The column of `dir` for this frame, made again when what it was made
    /// from changed.
    fn take(&mut self, dir: &Path, listing: Option<Arc<Vec<Entry>>>, pane: &Pane, pick: Option<String>) -> Column {
        let old = self.0.iter().position(|(d, _)| d == dir).map(|k| self.0.swap_remove(k).1);
        match old {
            Some(c) if c.layout.made == Made::of(listing.as_ref(), pane, &pick) => c,
            // New items: names fitted for the old ones would be wrong.
            _ => Column { layout: Layout::new(listing, pane, pick), names: Names::default() },
        }
    }
}

thread_local! {
    static COLUMNS: RefCell<Columns> = const { RefCell::new(Columns(Vec::new())) };
}

pub(super) fn columns_view(f: &mut F, app: &mut FilesApp, content: RectF, m: &mut dyn Measure) {
    let area = RectF::new(content.x, content.y, content.w, content.h - 8.0);
    f.hit(content, FileAction::Background { pane: 0 });
    // One sheet under all the columns, as Finder's: hairlines part them.
    f.sheet("cols", area, SHEET_R, false);
    let dirs = app.column_dirs();
    let selected_file = app.panes[0].selected().next().filter(|e| !e.is_dir()).cloned();
    let n = dirs.len();
    let total = n as f32 * (g::COL_W + 8.0) + if selected_file.is_some() { g::PREVIEW_W } else { -8.0 };
    // Scrolled to the far right, like the prototype.
    // Scrolled in whole columns, so the first one shown starts at the left
    // edge instead of sliding half under the sidebar.
    let step = g::COL_W + 8.0;
    let shift = ((total - area.w).max(0.0) / step).ceil() * step;
    let virt = app.panes[0].is_virtual();
    let col_x = |ci: usize| area.x + ci as f32 * (g::COL_W + 8.0) - shift;
    let shows = |ci: usize| col_x(ci) >= area.x - 0.5;
    // Parent columns come from the window's cache, read in the background.
    let listings: Vec<Option<Arc<Vec<Entry>>>> = dirs.iter().enumerate().map(|(ci, dir)| (shows(ci) && !virt && ci != n - 1).then(|| app.column_items(dir))).collect();
    // The current folder scrolls (wheel, arrow keys).
    if shows(n - 1) && !app.panes[0].is_empty() {
        let view = area.h - 10.0;
        if app.panes[0].reveal {
            if let Some(c) = app.panes[0].cursor() {
                app.scroll[0] = reveal(app.scroll[0], c as f32 * g::ROW36, (c + 1) as f32 * g::ROW36, view);
            }
            app.panes[0].reveal = false;
        }
        app.scroll[0] = app.scroll[0].clamp(0.0, (app.panes[0].len() as f32 * g::ROW36 - view).max(0.0));
    }
    let name_st = f.ts(13.0, 400, f.text1());
    let mut renaming = Renaming::new(f, app, 0, &name_st, m);
    // A copy (its listing is shared): the rows' thumbnails are asked of the app.
    let pane = &app.panes[0].clone();
    COLUMNS.with(|cols| {
        let mut cols = cols.borrow_mut();
        let mut kept = Vec::with_capacity(n);
        for ((ci, dir), listing) in dirs.iter().enumerate().zip(listings) {
            if !shows(ci) {
                // Off screen: kept as it was, for when it shows again.
                if let Some(k) = cols.0.iter().position(|(d, _)| d == dir) {
                    kept.push(cols.0.swap_remove(k));
                }
                continue;
            }
            let col = RectF::new(col_x(ci), area.y, g::COL_W, area.h);
            divider(f, col.x + col.w + 4.0, area);
            let pick = dirs.get(ci + 1).and_then(|d| d.file_name()).map(|s| s.to_string_lossy().into_owned());
            let mut column = cols.take(dir, listing, pane, pick.clone());
            let at = At { dir, last: virt || ci == n - 1, virt, pick: pick.as_deref(), col, scroll: app.scroll[0] + app.over[0], name_st: &name_st };
            draw_column(f, app, &mut column, pane, at, &mut renaming, m);
            kept.push((dir.clone(), column));
        }
        cols.0 = kept;
    });
    if let Some(e) = selected_file {
        let col = RectF::new(col_x(n), area.y, g::PREVIEW_W, area.h);
        preview_compact(f, app, &e, RectF::new(col.x + 14.0, col.y + 14.0, col.w - 28.0, col.h - 28.0), m);
    }
}

/// The sheet's corners, and the hairline between columns at `x`, short of
/// the sheet's top and foot.
const SHEET_R: f32 = 14.0;

fn divider(f: &mut F, x: f32, area: RectF) {
    if x > area.x + area.w - 1.0 {
        return;
    }
    let c = f.text2().with_alpha(if f.dark { 0.22 } else { 0.16 });
    f.plate("col-div", RectF::new(x.round() - 0.5, area.y + 10.0, 1.0, area.h - 20.0), PlateStyle::fill(0.5, c, c));
}

/// Where a column is and what it shows.
struct At<'a> {
    dir: &'a Path,
    /// The current folder's column (the only one of a virtual listing).
    last: bool,
    virt: bool,
    /// The folder picked in it (the next column's).
    pick: Option<&'a str>,
    col: RectF,
    /// The current folder's scroll.
    scroll: f32,
    /// The rows' names.
    name_st: &'a TextStyle,
}

/// One column's rows on screen; a parent column keeps the folder picked in
/// it in view, the current one is scrolled.
fn draw_column(f: &mut F, app: &mut FilesApp, column: &mut Column, pane: &Pane, at: At, renaming: &mut Renaming, m: &mut dyn Measure) {
    let name_st = at.name_st;
    let (picked, src, col) = (column.layout.picked, column.layout.src(pane), at.col);
    if src.len() == 0 {
        let st = f.ts(13.0, 400, f.text2());
        let w = m.text_width("Пусто", &st);
        f.line(col.x + (col.w - w) / 2.0, col.y + 5.0, 60.0, "Пусто", st);
        return;
    }
    let inner = RectF::new(col.x + 5.0, col.y + 5.0, col.w - 10.0, col.h - 10.0);
    let scroll = if at.last { at.scroll } else { picked.map_or(0.0, |i| reveal(0.0, i as f32 * g::ROW36, (i + 1) as f32 * g::ROW36, inner.h)) };
    f.clip(Some(inner));
    let from = f.out.len();
    // The current folder's rows the window's viewer may scroll into sight are drawn too.
    let area = if at.last { nova_app::reach(inner) } else { inner };
    for Row { i, y, sel } in rows_within(src, at.pick, at.last.then_some(pane), inner, area, scroll) {
        let e = src.get(i);
        f.ids.item(Some(Ids::key(&e.path)));
        let row = RectF::new(inner.x, y, inner.w, g::ROW36);
        if sel {
            f.chosen("crow-sel", row, 8.0);
        }
        thumb::art(f, app, e, row.x + 8.0, y + 6.0, 24.0);
        let chev = if e.is_dir() { 14.0 + 10.0 } else { 0.0 };
        let mut field = None;
        if let Some(shown) = renaming.take_for(&e.path) {
            field = Some(rename_pill(f, shown, row.x + 42.0, y + 9.0, row.w - 50.0 - chev - 14.0, *name_st));
        } else {
            let colors = f.catalog.colors(&e.tags);
            let dots = super::tag_dots::width(colors.len());
            let name = column.names.get(i, e, row.w, row.w - 50.0 - chev - dots, name_st, m);
            if dots > 0.0 {
                f.tag_dots(row.x + 42.0, y + g::ROW36 / 2.0, &colors);
            }
            f.line(row.x + 42.0 + dots, y, g::ROW36, name, *name_st);
        }
        if e.is_dir() {
            f.icon(RectF::new(row.x + row.w - 8.0 - 14.0, y + 11.0, 14.0, 14.0), Icon::ChevRight, f.text2());
        }
        let action = if at.virt { FileAction::Item { pane: 0, index: i, path: e.path.clone() } } else { FileAction::Column { dir: at.dir.to_owned(), name: e.name.clone() } };
        f.hit(row, action);
        if let Some(pill) = field {
            f.hit(pill, FileAction::Field(Focus::Rename));
        }
    }
    if at.last {
        f.scrolled(super::Part::Column, from, inner, (src.len() as f32 * g::ROW36 - inner.h).max(0.0));
    }
    f.clip(None);
    f.ids.item(None);
}

fn preview_compact(f: &mut F, app: &mut FilesApp, e: &Entry, r: RectF, m: &mut dyn Measure) {
    let info = f.ts(13.0, 400, f.text2());
    let bold = f.ts(13.0, 500, f.text1());
    let size = app.size_text(e);
    match app.preview(e) {
        Preview::Text(lines) => {
            let card = RectF::new(r.x, r.y, r.w, (lines.len().min(14) as f32 * 17.0 + 20.0).min(r.h - 60.0));
            f.field_glass("qltext", card, 12.0, false);
            let mono = TextStyle { size: 11.0, weight: 400, color: f.text1(), mono: true, read: 0, tracking: 0.0, italic: false };
            for (k, l) in lines.iter().take(((card.h - 20.0) / 17.0) as usize).enumerate() {
                f.line(card.x + 10.0, card.y + 10.0 + k as f32 * 17.0, 17.0, m.ellipsize(l, card.w - 20.0, &mono), mono);
            }
            let y = card.y + card.h + 12.0;
            center(f, r, y, &m.ellipsize(app.shown_name(e), r.w, &bold), bold, m);
            center(f, r, y + 18.0, &format!("{} · {size}", kind_name(e)), info, m);
        }
        _ => {
            let s = 120.0f32.min(r.w);
            thumb::art(f, app, e, r.x + (r.w - s) / 2.0, r.y + 20.0, s);
            let y = r.y + 20.0 + s + 12.0;
            center(f, r, y, &m.ellipsize(app.shown_name(e), r.w, &bold), bold, m);
            center(f, r, y + 18.0, &format!("{} · {size}", kind_name(e)), info, m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{theme, Mono};
    use super::super::{FileHit, View};
    use super::*;
    use crate::field::FieldViews;
    use nova_theme::Color;
    use nova_files::Kind;
    use nova_theme::Mode;

    fn entry(name: String, dir: bool, hidden: bool) -> Entry {
        let kind = if dir { Kind::Dir } else { Kind::File };
        Entry { path: PathBuf::from("/big").join(&name), name, kind, size: 1, created: None, modified: None, hidden, symlink: false, executable: false,
            tags: Vec::new() }
    }

    fn big(n: usize) -> Vec<Entry> {
        (0..n).map(|i| entry(format!("item-{i:06}"), i % 7 == 0, i % 5 == 0)).collect()
    }

    /// Counts the measured names (texts starting "item-").
    struct Counting(usize);
    impl Measure for Counting {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            self.0 += text.starts_with("item-") as usize;
            Mono.text_width(text, style)
        }
    }

    const INNER: RectF = RectF { x: 5.0, y: 5.0, w: g::COL_W - 10.0, h: 590.0 };

    /// What the view did before: every item collected, then the rows on
    /// screen picked out of them.
    fn full_walk(items: Vec<&Entry>, pick: Option<&str>, selection: Option<&std::collections::BTreeSet<usize>>, scroll: Option<f32>) -> Vec<(usize, f32, bool, String)> {
        let span = |i: usize| (i as f32 * g::ROW36, (i + 1) as f32 * g::ROW36);
        let picked = items.iter().position(|e| e.is_dir() && pick == Some(e.name.as_str()));
        let scroll = scroll.unwrap_or_else(|| picked.map_or(0.0, |i| reveal(0.0, span(i).0, span(i).1, INNER.h)));
        visible_rows(items.len(), INNER.y, g::ROW36, 0.0, INNER, scroll)
            .into_iter()
            .map(|(i, y)| {
                let e = items[i];
                let sel = (e.is_dir() && pick == Some(e.name.as_str())) || selection.is_some_and(|s| s.contains(&i));
                (i, y, sel, e.name.clone())
            })
            .collect()
    }

    fn shown(src: Src, rows: Vec<Row>) -> Vec<(usize, f32, bool, String)> {
        rows.into_iter().map(|r| (r.i, r.y, r.sel, src.get(r.i).name.clone())).collect()
    }

    #[test]
    fn a_column_shows_what_the_full_walk_showed() {
        let listing = Arc::new(big(20_000));
        let mut pane = Pane::default();
        for show_hidden in [false, true] {
            pane.show_hidden = show_hidden;
            for pick in [None, Some("item-000007"), Some("item-013433"), Some("item-019985"), Some("item-000001")] {
                let layout = Layout::new(Some(listing.clone()), &pane, pick.map(str::to_owned));
                let scroll = layout.picked.map_or(0.0, |i| reveal(0.0, i as f32 * g::ROW36, (i + 1) as f32 * g::ROW36, INNER.h));
                let src = layout.src(&pane);
                let items = listing.iter().filter(|e| show_hidden || !e.hidden).collect();
                assert_eq!(shown(src, rows_on_screen(src, pick, None, INNER, scroll)), full_walk(items, pick, None, None), "{show_hidden} {pick:?}");
            }
        }
        // The current folder, scrolled, with its selection.
        pane.show_virtual(big(20_000));
        for i in [0, 3, 400, 401, 9_999, 19_999] {
            pane.toggle(i);
        }
        let selected: std::collections::BTreeSet<usize> = pane.selected_rows().into_iter().collect();
        let layout = Layout::new(None, &pane, None);
        let src = layout.src(&pane);
        for scroll in [0.0, 14_400.0, 359_999.5, 719_410.0] {
            let rows = rows_on_screen(src, None, Some(&pane), INNER, scroll);
            assert_eq!(shown(src, rows), full_walk(pane.items().collect(), None, Some(&selected), Some(scroll)), "scroll {scroll}");
        }
    }

    fn app_with(n: usize) -> (FilesApp, PathBuf) {
        let d = std::env::temp_dir().join(format!("nova-files-cols-{n}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.set_view(View::Columns);
        app.panes[0].show_virtual(big(n));
        (app, d)
    }

    /// One frame of the columns view: what can be clicked.
    fn frame(app: &mut FilesApp, m: &mut dyn Measure) -> Vec<FileHit> {
        let t = theme();
        let (mut out, mut hits, mut views) = (Vec::new(), Vec::new(), FieldViews::default());
        let mut f = F { out: &mut out, hits: &mut hits, p: t.palette(Mode::Light), theme: &t, dark: false, accent: t.accent.chosen, ids: Ids::new("f"), preedit: "", field: None, views: &mut views, pressed: &[], plates: &mut Default::default(), special: Vec::new(), catalog: Default::default(), search_at: None, clip: None, places: Vec::new(), scrolled: Vec::new() };
        columns_view(&mut f, app, RectF::new(200.0, 46.0, 1000.0, 620.0), m);
        hits
    }

    fn items(hits: &[FileHit]) -> Vec<usize> {
        hits.iter().filter_map(|h| match h.action { FileAction::Item { index, .. } => Some(index), _ => None }).collect()
    }

    #[test]
    fn a_frame_of_a_big_column_looks_only_at_its_rows_on_screen() {
        let (mut app, d) = app_with(100_000);
        app.scroll[0] = 1_234_567.0;
        let mut m = Counting(0);
        let hits = frame(&mut app, &mut m);
        let on_screen = items(&hits);
        // The first one cut by the column's top edge too.
        let first = (1_234_567.0 / g::ROW36).floor() as usize;
        assert_eq!(on_screen, (first..first + on_screen.len()).collect::<Vec<_>>(), "the rows at the scroll");
        assert!((16..=18).contains(&on_screen.len()));
        assert_eq!(m.0, on_screen.len(), "one name measured per row on screen");
        // Nothing changed: nothing is measured again.
        assert_eq!(items(&frame(&mut app, &mut m)), on_screen);
        assert_eq!(m.0, on_screen.len());
        // Scrolled by two rows: only the two new ones are.
        app.scroll[0] += 2.0 * g::ROW36;
        let moved = items(&frame(&mut app, &mut m));
        assert_eq!(moved[0], first + 2);
        assert_eq!(m.0, on_screen.len() + 2);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn names_are_fitted_again_only_when_items_width_or_style_change() {
        let mut pane = Pane::default();
        pane.show_virtual(big(10));
        let (dir, st) = (Path::new("/big"), TextStyle { size: 13.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false });
        let bold = TextStyle { weight: 500, ..st };
        let mut cols = Columns(Vec::new());
        let mut m = Counting(0);
        let mut c = cols.take(dir, None, &pane, None);
        let e = pane.item(1).clone();
        c.names.get(1, &e, 200.0, 150.0, &st, &mut m);
        c.names.get(1, &e, 200.0, 150.0, &st, &mut m);
        assert_eq!(m.0, 1);
        c.names.get(1, &e, 180.0, 130.0, &st, &mut m);
        c.names.get(1, &e, 180.0, 130.0, &bold, &mut m);
        assert_eq!(m.0, 3, "a new width or style fits it again");
        cols.0.push((dir.to_owned(), c));
        let mut c = cols.take(dir, None, &pane, None);
        c.names.get(1, &e, 180.0, 130.0, &bold, &mut m);
        assert_eq!(m.0, 3, "the same items keep their names between frames");
        cols.0.push((dir.to_owned(), c));
        pane.show_virtual(big(11));
        let mut c = cols.take(dir, None, &pane, None);
        c.names.get(1, &e, 180.0, 130.0, &bold, &mut m);
        assert_eq!(m.0, 4, "new items are fitted again");
        // A parent column is laid out again for a new listing, not per frame.
        let listing = Arc::new(big(50));
        let made = |cols: &mut Columns, l: &Arc<Vec<Entry>>| {
            let c = cols.take(dir, Some(l.clone()), &pane, Some("item-000007".into()));
            let ptr = c.layout.shown.as_ptr();
            cols.0.push((dir.to_owned(), c));
            ptr
        };
        let a = made(&mut cols, &listing);
        assert_eq!(made(&mut cols, &listing), a);
        assert_ne!(made(&mut cols, &Arc::new(big(50))), a);
    }

    /// `cargo test --release -p nova-files-app columns_frame_timing -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn columns_frame_timing() {
        let (mut app, d) = app_with(100_000);
        app.scroll[0] = 1_000_000.0;
        let n = 200;
        let start = std::time::Instant::now();
        for _ in 0..n {
            frame(&mut app, &mut Mono);
        }
        eprintln!("columns frame, 100k items: {:?}", start.elapsed() / n);
        std::fs::remove_dir_all(d).unwrap();
    }
}
