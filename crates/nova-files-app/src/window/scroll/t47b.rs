// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T47b: the scrollers the window's viewer (Remote Navision's Mac) could
//! not scroll yet — the sidebar, «Свойства» and the current folder of
//! «Колонки» — say it may (`Hint::Scroll` under the scroller's own key),
//! take its offset, and where the layout cuts the unseen rows away (the
//! sidebar, a column) lay them out over `nova_app::reach(view)`, clipped
//! to the view: the viewer moves the prims by up to a window's height
//! before the next frame and shows what that frame will.

use super::{PROPS, SIDEBAR};
use crate::ui::tests::many;
use crate::ui::FileAction;
use crate::window::FilesWindow;
use nova_app::prints::{assert_seen_alike, beyond, seen, Frames};
use nova_app::{Prim, RectF};
use nova_files::View;
use nova_paint::hint::Hint;
use std::sync::Arc;

/// A `Scroll` hint: key, range, view, laid, max.
type Scroll = (String, (u32, u32), RectF, f32, f32);

fn scrolls(hints: &[Hint]) -> Vec<Scroll> {
    hints
        .iter()
        .filter_map(|h| match h {
            Hint::Scroll { key, range, view, laid, max, .. } => Some((key.clone(), *range, *view, *laid, *max)),
            _ => None,
        })
        .collect()
}

/// The key of the window's scroller `which`.
fn key_of(w: &FilesWindow, which: usize) -> String {
    let key = w.scrollers[which].key().map(str::to_owned);
    assert!(key.is_some(), "the scroller {which} is keyed (T47)");
    key.unwrap_or_default()
}

/// The hint keyed `key` the window put drawn with nothing put by the
/// viewer, failing with the kinds it put instead.
fn first_hint(w: &mut FilesWindow, f: &mut Frames, key: &str, what: &str) -> Scroll {
    let first = f.viewed(w, 16, &[]);
    let hint = scrolls(&first.hints).into_iter().find(|s| s.0 == key);
    let put: Vec<_> = scrolls(&first.hints).into_iter().map(|s| s.0).collect();
    let kinds: Vec<_> = first.hints.iter().map(Hint::kind).collect();
    assert!(hint.is_some(), "{what} says the viewer may scroll it (Hint::Scroll keyed «{key}»); scroll hints put: {put:?}, all: {kinds:?}");
    hint.unwrap_or_default()
}

/// Drawn with the viewer putting `key` at `to`: the prims and the hint.
fn laid(f: &mut Frames, w: &mut FilesWindow, key: &str, to: f32, what: &str) -> (Vec<Prim>, Vec<crate::ui::FileHit>, Scroll) {
    let drawn = f.viewed(w, 0, &[(key, to)]);
    let hint = scrolls(&drawn.hints).into_iter().find(|s| s.0 == key);
    assert!(hint.is_some(), "{what}: the hint keyed «{key}» at {to}");
    let hint = hint.unwrap_or_default();
    assert!(drawn.taken.contains(key) && drawn.moved.is_empty(), "{what} took the viewer's offset {to}: taken {:?}, moved {:?}", drawn.taken, drawn.moved);
    assert!((hint.3 - to).abs() < 1.0, "{what}: laid out where the viewer put it, {to}: {}", hint.3);
    (drawn.prims, w.hits.clone(), hint)
}

/// The part keyed `key`, laid out at `at` and moved by each of `dys`
/// (within its `max` and a window's height `far`), is what the window
/// lays out at `at` plus that, to 1/256 px. `cut`: its layout leaves out
/// what is not seen, so the reach must lay out more than the view.
fn shifts_alike(f: &mut Frames, w: &mut FilesWindow, key: &str, at: f32, dys: &[f32], cut: bool, what: &str) -> RectF {
    let (prims, _, (_, range, view, from, _)) = laid(f, w, key, at, what);
    assert!(prims.contains(&Prim::Clip(Some(view))), "{what}: clipped to the view {view:?}, not to the reach");
    if cut {
        assert!(beyond(&prims, range, view) > 0, "{what}: rows past the view are laid out (the reach), at {at} in {view:?}");
    }
    for &dy in dys {
        let (moved, _, (_, moved_range, moved_view, to, _)) = laid(f, w, key, at + dy, what);
        // What the viewer moves the prims by: from one laid offset to the other.
        let dy = to - from;
        assert_eq!(moved_view, view, "{what}: the view stays");
        let shifted = seen(&prims, range, view, -dy);
        let wanted = seen(&moved, moved_range, view, 0.0);
        assert!(!wanted.is_empty(), "{what}: something shows at {}", at + dy);
        assert_seen_alike(&shifted, &wanted, &format!("{what} at {at} moved by {dy}"));
    }
    view
}

/// Offsets inside `[0, max]` a window's height `far` apart at most: the
/// middle, and moves from it either way.
fn within(max: f32, far: f32) -> (f32, Vec<f32>) {
    let at = max / 2.0;
    let step = |k: f32| (k * max).min(0.99 * far);
    (at, vec![step(0.37), step(0.45), -step(0.41)])
}

/// The sidebar of a short window (900×200) is taller than its panel: the
/// viewer scrolls it, its rows laid out over the reach.
#[test]
fn t47b_the_sidebar_says_the_viewer_may_scroll_it_and_lays_its_rows_over_the_reach() {
    const SIZE: (f32, f32) = (900.0, 200.0);
    let d = many("t47b-side", 30);
    let mut w = FilesWindow::new(&d, Arc::new(|| {}));
    w.app.wait_idle();
    w.app.set_view(View::List);
    let mut f = Frames::new(SIZE, None);
    f.settled(&mut w);
    let key = key_of(&w, SIDEBAR);
    let (_, _, view, _, max) = first_hint(&mut w, &mut f, &key, "the sidebar");
    let panel = w.hits.iter().find(|h| h.action == FileAction::Sidebar).map(|h| h.rect);
    assert_eq!(Some(view), panel, "the hint's view is the sidebar's panel");
    assert!(max > 0.0, "the sidebar of a 300 px window scrolls: max {max}");
    let (at, dys) = within(max, SIZE.1);
    let view = shifts_alike(&mut f, &mut w, &key, at, &dys, true, "the sidebar");
    // The rows of the reach are laid out, not clickable outside the panel.
    let (_, hits, _) = laid(&mut f, &mut w, &key, at, "the sidebar");
    let rows = hits.iter().filter(|h| matches!(h.action, FileAction::GoPath(_) | FileAction::GoPlace(_) | FileAction::Section(_)));
    for h in rows {
        let inside = h.rect.y >= view.y - 0.5 && h.rect.y + h.rect.h <= view.y + view.h + 0.5;
        assert!(inside, "a row is clicked only inside the panel: {:?} in {view:?}", h.rect);
    }
    std::fs::remove_dir_all(d).unwrap();
}

/// «Свойства» of a short window (1000×500): the sections scroll under
/// the panel's top; the viewer scrolls them.
#[test]
fn t47b_props_say_the_viewer_may_scroll_them() {
    const SIZE: (f32, f32) = (1000.0, 500.0);
    let d = many("t47b-props", 3);
    let mut w = FilesWindow::new(&d, Arc::new(|| {}));
    w.app.wait_idle();
    w.app.panes[0].select_only(0);
    w.app.open_props();
    w.app.wait_idle();
    let mut f = Frames::new(SIZE, None);
    f.settled(&mut w);
    let body = w.hits.iter().find(|h| h.action == FileAction::PropsBody).map(|h| h.rect);
    assert!(body.is_some(), "«Свойства» are open and take the wheel");
    let key = key_of(&w, PROPS);
    let (_, _, view, _, max) = first_hint(&mut w, &mut f, &key, "«Свойства»");
    assert_eq!(Some(view), body, "the hint's view is the sections' body under the panel's top");
    assert!(max > 0.0, "the sections of a 500 px window scroll: max {max}");
    let (at, dys) = within(max, SIZE.1);
    // Every section is drawn whatever the offset: no reach to ask for.
    shifts_alike(&mut f, &mut w, &key, at, &dys, false, "«Свойства»");
    std::fs::remove_dir_all(d).unwrap();
}

/// «Колонки» over 300 files: the current folder's column scrolls under
/// the first pane's key; the viewer scrolls it, its rows laid out over
/// the reach.
#[test]
fn t47b_the_current_column_says_the_viewer_may_scroll_it_and_lays_its_rows_over_the_reach() {
    const SIZE: (f32, f32) = (1018.0, 604.0);
    let d = many("t47b-cols", 300);
    let mut w = FilesWindow::new(&d, Arc::new(|| {}));
    w.app.wait_idle();
    w.app.set_view(View::Columns);
    let mut f = Frames::new(SIZE, None);
    f.settled(&mut w);
    let key = key_of(&w, 0);
    let (_, _, view, _, max) = first_hint(&mut w, &mut f, &key, "the current column");
    assert!(view.h < SIZE.1 && view.w < SIZE.0 / 2.0, "the view is the column's, not the window's: {view:?}");
    let far = SIZE.1;
    let at = 2.0 * far;
    assert!(max >= at + far, "300 rows scroll farther than two windows and the reach: max {max}");
    let view = shifts_alike(&mut f, &mut w, &key, at, &[0.37 * far, 0.99 * far, -0.71 * far], true, "the current column");
    let (_, hits, _) = laid(&mut f, &mut w, &key, at, "the current column");
    let in_column = |r: RectF| r.x >= view.x - 0.5 && r.x < view.x + view.w;
    let rows: Vec<_> = hits.iter().filter(|h| matches!(h.action, FileAction::Column { .. }) && in_column(h.rect)).collect();
    assert!(!rows.is_empty(), "the column's rows are clickable");
    for h in rows {
        let inside = h.rect.y >= view.y - 0.5 && h.rect.y + h.rect.h <= view.y + view.h + 0.5;
        assert!(inside, "a row of the reach is clicked only inside the column: {:?} in {view:?}", h.rect);
    }
    std::fs::remove_dir_all(d).unwrap();
}

/// Locally (no viewer) nothing changes: no hint is recorded, and the
/// column lays out only the rows its view shows (the reach is the view).
#[test]
fn t47b_guard_locally_the_column_lays_out_only_what_shows() {
    const SIZE: (f32, f32) = (1018.0, 604.0);
    let d = many("t47b-cols-local", 300);
    let mut w = FilesWindow::new(&d, Arc::new(|| {}));
    w.app.wait_idle();
    w.app.set_view(View::Columns);
    let mut f = Frames::new(SIZE, None);
    f.settled(&mut w);
    w.app.scroll[0] = 2000.0;
    let prims = f.frame(&mut w, 16);
    let texts = prims.iter().filter(|p| matches!(p, Prim::Text { text, .. } if text.starts_with('f') && text.ends_with(".txt"))).count();
    assert!(texts > 0 && texts < 40, "a 604 px column shows a screenful of its 300 rows, not more: {texts}");
    std::fs::remove_dir_all(d).unwrap();
}
