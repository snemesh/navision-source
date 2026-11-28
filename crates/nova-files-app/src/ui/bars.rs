// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The bars above and below the content: the toolbar laid out as Finder's
//! (back and forward, the folder's name; the views, sorting, the action
//! menu, Nova and the search at the right end), every control one height
//! on one line, what does not fit in «»»; and under the content one footer row — the path's crumbs
//! at the left as Finder's path bar, the status at the right as Explorer's
//! status bar — under a single hairline.

use super::field::Shown;
use super::fit::{fit, Part, Search, Slot, Want, NAV_GAP};
use super::{g, kbd, FileAction, F};
use nova_app::Measure;
use nova_anim::RectF;
use nova_files::{FilesApp, Focus, Place, Tucked, View};
use nova_paint::{accent::label_on, button::{Size, ICON}};
use nova_paint::{Glass, Icon, PlateStyle, Thin, Tint, GROOVE_INSET};

/// The toolbar in its row `main` ([`g::TOOL_H`] high, between the main
/// area's edges). What does not fit a narrow window goes into «»» by
/// priority ([`fit`]), the folder's name cut with an ellipsis.
pub(super) fn toolbar(f: &mut F, app: &mut FilesApp, main: RectF, m: &mut dyn Measure) {
    let y = main.y;
    let (b, by, io) = (Size::M.height(), y + (g::TOOL_H - Size::M.height()) / 2.0, (Size::M.height() - ICON) / 2.0);
    let ground = f.ground();
    let st = f.ts(15.0, 600, f.text1());
    // A picker shows what the asking app called it.
    let title = app.picker.as_ref().map(|p| p.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| app.title());
    let ph = Size::M.height() - 2.0 * GROOVE_INSET;
    let seg_w = ICON + ph;
    let views_w = 2.0 * GROOVE_INSET + app.views().len() as f32 * seg_w;
    let focused = app.focus() == Some(Focus::Search);
    let search = if focused || !app.query().is_empty() || !app.search_tags().is_empty() { Search::Pinned } else { Search::Free };
    // A picker asks nothing: its window answers another app.
    let want = Want { button: b, views: views_w, sort: b + 14.0, actions: app.picker.is_none(), search, search_wide: SEARCH_W, search_narrow: SEARCH_NARROW, title: m.text_width(&title, &st) };
    let fit = fit(main.w, &want);
    let at = |s: Slot| RectF::new(main.x + s.x, by, s.w, b);

    // Back / forward: round glass buttons of size M, dead where there is nowhere to go.
    if fit.nav {
        let dual = app.view == View::Dual;
        let pane = &app.panes[0];
        let (can_back, can_fwd) = (!dual && (pane.can_back() || app.place != Place::Dir), !dual && pane.can_forward());
        for (i, (icon, enabled, action)) in [(Icon::ChevLeft, can_back, FileAction::Back), (Icon::ChevRight, can_fwd, FileAction::Forward)].into_iter().enumerate() {
            let r = RectF::new(main.x + i as f32 * (b + NAV_GAP), by, b, b);
            let glass = Glass::button(b, Tint::Clear, &ground);
            f.liquid("nav", r, &if enabled { glass.pressed(f.press(&action)) } else { glass.disabled() });
            f.icon(RectF::new(r.x + io, r.y + io, ICON, ICON), icon, f.text1().with_alpha(if enabled { 1.0 } else { 0.45 }));
            if enabled {
                f.hit(r, action);
            }
        }
    }
    if fit.title_w > 0.0 {
        let title = m.ellipsize(&title, fit.title_w, &st);
        f.line(main.x + fit.title_x, y, g::TOOL_H, title, st);
    }
    for slot in fit.slots.iter().copied() {
        let r = at(slot);
        match slot.part {
            // The search: a field as tall as the buttons, on their line, or
            // its magnifier alone in a narrow bar, as Finder's.
            Part::Search if r.w > b => search_field(f, app, r, focused, m),
            Part::Search => {
                f.liquid("find", r, &Glass::button(b, Tint::Clear, &ground));
                f.icon(RectF::new(r.x + io, r.y + io, ICON, ICON), Icon::Search, f.text1());
                f.hit(r, FileAction::Field(Focus::Search));
            }
            // «Спросить про папку»: round accent glass.
            Part::Ask => {
                let accent = f.accent[1];
                f.liquid("ask", r, &Glass::button(b, Tint::Accent(accent), &ground).pressed(f.press(&FileAction::AskFolder)));
                f.icon(RectF::new(r.x + io, r.y + io, ICON, ICON), Icon::Spark, label_on(accent, &ground));
                f.hit(r, FileAction::AskFolder);
            }
            // «⋯»: what the selection's menu offers, or the folder's.
            Part::Actions => {
                f.liquid("more", r, &Glass::button(b, Tint::Clear, &ground).pressed(f.press(&FileAction::ActionMenu)));
                f.icon(RectF::new(r.x + io, r.y + io, ICON, ICON), Icon::More, f.text1());
                f.hit(r, FileAction::ActionMenu);
            }
            // Sorting: the order's icon and a chevron, Finder's group button.
            Part::Sort => {
                f.liquid("sort", r, &Glass::button(b, Tint::Clear, &ground).pressed(f.press(&FileAction::SortMenu)));
                f.icon(RectF::new(r.x + io - 2.0, r.y + io, ICON, ICON), Icon::List, f.text1());
                f.icon(RectF::new(r.x + r.w - 8.0 - 10.0, r.y + (b - 10.0) / 2.0, 10.0, 10.0), Icon::ChevronDown, f.text2());
                f.hit(r, FileAction::SortMenu);
            }
            Part::Views => views(f, app, r, seg_w, ph),
            // «»»: two chevrons, what did not fit.
            Part::More => {
                let tucked = tucked(&fit.tucked);
                let action = FileAction::Overflow(tucked);
                f.liquid("overflow", r, &Glass::button(b, Tint::Clear, &ground).pressed(f.press(&action)));
                let c = 12.0;
                for dx in [-3.0, 3.0] {
                    f.icon(RectF::new(r.x + (b - c) / 2.0 + dx, r.y + (b - c) / 2.0, c, c), Icon::ChevRight, f.text1());
                }
                f.hit(r, action);
            }
        }
    }
}

/// What went into «»», for its menu.
fn tucked(parts: &[Part]) -> Tucked {
    let has = |p| parts.contains(&p);
    Tucked { views: has(Part::Views), sort: has(Part::Sort), actions: has(Part::Actions), ask: has(Part::Ask), search: has(Part::Search) }
}

/// The search field in `s`.
fn search_field(f: &mut F, app: &FilesApp, s: RectF, focused: bool, m: &mut dyn Measure) {
    let b = s.h;
    f.field_glass("search", s, b / 2.0, focused);
    f.icon(RectF::new(s.x + 10.0, s.y + (b - 14.0) / 2.0, 14.0, 14.0), Icon::Search, f.text2());
    let st = f.ts(13.0, 400, f.text1());
    let shown = Shown::new(app.query(), if focused { f.preedit } else { "" }, &st, m);
    // A search that is on has a ✕ that ends it (Esc does the same).
    let clear = !app.query().is_empty();
    let end = s.x + s.w - if clear { 30.0 } else { 12.0 };
    // The tags it is narrowed to stand first, then the words.
    let (from, chips) = super::search_tags::chips(f, app, s, s.x + 30.0, end, m);
    let text = RectF::new(from, s.y, (end - from).max(0.0), b);
    let x = RectF::new(s.x + s.w - 26.0, s.y + (b - 20.0) / 2.0, 20.0, 20.0);
    if clear {
        f.icon(RectF::new(x.x + 4.0, x.y + 4.0, 12.0, 12.0), Icon::Close, f.text2());
    }
    f.search_at = Some(s);
    if shown.is_empty() && app.search_tags().is_empty() {
        let hint = f.ts(13.0, 400, f.text2());
        f.line(text.x, s.y, b, m.ellipsize("Поиск", text.w, &hint), hint);
    }
    shown.draw(f, Focus::Search, text, st, focused);
    if focused {
        f.field = Some(s);
    }
    f.hit(s, FileAction::Field(Focus::Search));
    // After the field: the later hit is on top.
    for (r, name) in chips {
        f.hit(r, FileAction::DropSearchTag(name));
    }
    if clear {
        f.hit(x, FileAction::ClearSearch);
    }
}

/// The views in `r`: the kit's segments, a groove of size M with a glass
/// plate under the chosen icon, padding half the plate's height. The plate
/// slides to a new choice, under all the icons.
fn views(f: &mut F, app: &FilesApp, r: RectF, seg_w: f32, ph: f32) {
    let ground = f.ground();
    f.thin("views", r, &Thin::groove(r.h, None, &ground));
    let segs: Vec<RectF> = (0..app.views().len()).map(|i| RectF::new(r.x + GROOVE_INSET + i as f32 * seg_w, r.y + GROOVE_INSET, seg_w, ph)).collect();
    if let Some(chosen) = app.views().iter().position(|&v| v == app.view) {
        let plate = f.plates.lay(VIEWS, chosen, &segs);
        let id = f.id("view-on");
        f.out.extend(plate.prims(&id, Glass::in_groove(ph, Tint::Clear, &ground)));
    }
    for (&v, &s) in app.views().iter().zip(&segs) {
        let on = app.view == v;
        let icon = match v {
            View::Icons => Icon::Grid,
            View::List => Icon::List,
            View::Columns => Icon::Columns,
            View::Dual => Icon::Split,
        };
        f.icon(RectF::new(s.x + (seg_w - ICON) / 2.0, s.y + (ph - ICON) / 2.0, ICON, ICON), icon, if on { f.text1() } else { f.text2() });
        f.hit(s, FileAction::SetView(v));
    }
}

/// The views' segments, to the window's [`nova_app::slide::Segments`].
pub(super) const VIEWS: &str = "views";

/// The search field's width, and in a narrower toolbar.
const SEARCH_W: f32 = 200.0;
const SEARCH_NARROW: f32 = 150.0;

/// The footer row `r` under the content: one hairline over it, the
/// path's crumbs at the left (or the address being typed, or the dual
/// view's hints) and the status at the right: how many items, their size,
/// what is hidden, what is free.
pub(super) fn footer(f: &mut F, app: &mut FilesApp, r: RectF, m: &mut dyn Measure) {
    f.rule("footline", r.x, r.y, r.w);
    let row = RectF::new(r.x, r.y + 1.0, r.w, r.h - 1.0);
    let status = status_text(app);
    let st = f.ts(11.5, 400, f.text2());
    // A running job's bar goes before its words.
    let fraction = app.job_fraction();
    let bar = if fraction.is_some() { JOB_BAR_W + JOB_BAR_GAP } else { 0.0 };
    // The status keeps up to half the row; the path has the rest.
    let status = m.ellipsize(&status, (row.w / 2.0 - bar).max(0.0), &st);
    let text_w = m.text_width(&status, &st);
    f.line(row.x + row.w - text_w - FOOT_PAD, row.y, row.h, status, st);
    if let Some(done) = fraction {
        job_bar(f, row.x + row.w - text_w - FOOT_PAD - bar, row.y + row.h / 2.0, done);
    }
    let sw = text_w + bar;
    let left = RectF::new(row.x, row.y, (row.w - sw - 2.0 * FOOT_PAD - 16.0).max(0.0), row.h);
    let y = row.y + (row.h - 24.0) / 2.0;
    if app.view == View::Dual {
        dual_hints(f, left, y, m);
    } else if app.focus() == Some(Focus::GoTo) {
        address(f, app, RectF::new(left.x, row.y + (row.h - 26.0) / 2.0, left.w.max(120.0), 26.0), m);
    } else {
        // Outside the crumbs the row takes an address (Explorer's address bar).
        f.hit(left, FileAction::GoTo);
        if app.place != Place::Dir {
            let st = f.ts(12.0, 500, f.text1());
            f.line(left.x + FOOT_PAD, y, 24.0, app.title(), st);
        } else {
            crumbs(f, app, 0, left.x + FOOT_PAD - 8.0, y, left.w, m);
        }
    }
}

/// The footer's text inset from the main area's edges.
const FOOT_PAD: f32 = 8.0;

/// A running job's bar in the footer: its width, height and the gap to the
/// status after it.
const JOB_BAR_W: f32 = 64.0;
const JOB_BAR_H: f32 = 4.0;
const JOB_BAR_GAP: f32 = 8.0;

/// The bar of a job `done` (0 to 1) at `x`, centred on `mid_y`: a faint
/// groove filled with the accent. It moves only when the job wakes the
/// window (at most ten times a second), never on its own.
fn job_bar(f: &mut F, x: f32, mid_y: f32, done: f32) {
    let groove = RectF::new(x, mid_y - JOB_BAR_H / 2.0, JOB_BAR_W, JOB_BAR_H);
    let track = f.text2().with_alpha(0.22);
    f.plate("jobbar", groove, PlateStyle::fill(JOB_BAR_H / 2.0, track, track));
    let w = (JOB_BAR_W * done.clamp(0.0, 1.0)).max(JOB_BAR_H);
    let fill = f.accent[0];
    f.plate("jobfill", RectF::new(x, groove.y, w, JOB_BAR_H), PlateStyle::fill(JOB_BAR_H / 2.0, fill, fill));
}

/// The dual view's keys: Alt при перетаскивании — копия, F5, F6, Tab — as
/// many as fit `r`.
fn dual_hints(f: &mut F, r: RectF, y: f32, m: &mut dyn Measure) {
    let st = f.ts(12.0, 400, f.text2());
    let small_kbd = f.ts(11.0, 500, f.text1());
    let mut hx = r.x + FOOT_PAD;
    for (key, text) in [("Alt", "при перетаскивании — копия"), ("F5", "копировать"), ("F6", "переместить"), ("Tab", "другая панель")] {
        let kw = (m.text_width(key, &small_kbd) + 14.0).max(22.0);
        let tw = m.text_width(text, &st);
        if hx + kw + 6.0 + tw > r.x + r.w {
            break;
        }
        kbd(f, RectF::new(hx, y + 3.0, kw, 18.0));
        f.line(hx + (kw - m.text_width(key, &small_kbd)) / 2.0, y + 3.0, 18.0, key, small_kbd);
        hx += kw + 6.0;
        f.line(hx, y, 24.0, text, st);
        hx += tw + 14.0;
    }
}

/// The status: «18 объектов · 3,6 ГБ · скрыто 21 · 1,4 ТБ доступно». A
/// running job takes the whole line: its queue and «Esc — отмена» must not
/// be cut off by the folder's summary in a narrow window.
fn status_text(app: &mut FilesApp) -> String {
    if let Some(job) = app.job_status() {
        return job;
    }
    let (lead, size, hidden) = app.status();
    let mut parts = vec![lead, size];
    if hidden > 0 && app.view != View::Dual {
        parts.push(format!("скрыто {hidden}"));
    }
    parts.extend(app.free_space().map(|b| format!("{} доступно", nova_words::size(b))));
    parts.join(" · ")
}

/// The address being typed, in place of the crumbs.
fn address(f: &mut F, app: &FilesApp, r: RectF, m: &mut dyn Measure) {
    let Some(field) = app.field(Focus::GoTo) else { return };
    f.field_glass("address", r, r.h / 2.0, true);
    f.icon(RectF::new(r.x + 10.0, r.y + (r.h - 12.0) / 2.0, 12.0, 12.0), Icon::Folder, f.text2());
    let st = f.ts(12.0, 400, f.text1());
    let shown = Shown::new(field, f.preedit, &st, m);
    let text = RectF::new(r.x + 28.0, r.y, r.w - 28.0 - 10.0, r.h);
    shown.draw(f, Focus::GoTo, text, st, true);
    f.field = Some(r);
    f.hit(r, FileAction::Field(Focus::GoTo));
}

pub(super) fn crumbs(f: &mut F, app: &FilesApp, pane: usize, x: f32, y: f32, max_w: f32, m: &mut dyn Measure) {
    let path = app.panes[pane].cwd.clone();
    let parts = app.crumbs(&path);
    let mut cx = x;
    let n = parts.len();
    for (k, (label, p, home_root)) in parts.into_iter().enumerate() {
        let last = k == n - 1;
        let st = f.ts(12.0, if last { 500 } else { 400 }, if last { f.text1() } else { f.text2() });
        // Each crumb with its folder's icon, as Finder's path bar has them.
        let icon_w = 12.0 + 5.0;
        let w = m.text_width(&label, &st) + 16.0 + icon_w;
        if cx + w > x + max_w {
            break;
        }
        let icon = if k > 0 { Icon::Folder } else if home_root { Icon::Home } else { Icon::Server };
        f.icon(RectF::new(cx + 8.0, y + 6.0, 12.0, 12.0), icon, st.color);
        f.line(cx + 8.0 + icon_w, y, 24.0, label, st);
        f.hit(RectF::new(cx, y, w, 24.0), FileAction::Crumb { pane, path: p });
        cx += w;
        if !last {
            f.icon(RectF::new(cx + 1.0, y + 6.0, 12.0, 12.0), Icon::ChevRight, f.text2().with_alpha(0.6));
            cx += 14.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{body, many, texts, theme, Mono};
    use super::super::{files_body, FileHit, STRIP};
    use super::*;
    use crate::field::FieldViews;
    use nova_app::{slide::Plates, Prim, Strip};
    use nova_theme::Mode;

    /// The window's controls at the strip's right end, as the compositor's.
    const CONTROLS: f32 = 106.0;

    fn at_width(app: &mut FilesApp, w: f32) -> (Vec<Prim>, Vec<FileHit>) {
        let strip = Some(Strip { height: STRIP as f32, controls: CONTROLS });
        let b = files_body(app, &mut FieldViews::default(), (w, 600.0), strip, &theme(), Mode::Light, "", &[], &mut Plates::default(), &mut Mono);
        (b.prims, b.hits)
    }

    /// The toolbar's hits: those in the strip.
    fn bar_hits(hits: &[FileHit]) -> Vec<&FileHit> {
        hits.iter().filter(|h| h.rect.y + h.rect.h <= STRIP as f32 && !matches!(h.action, FileAction::GoPath(_) | FileAction::GoPlace(_) | FileAction::Section(_) | FileAction::MakeXdgDirs)).collect()
    }

    #[test]
    fn at_every_width_the_toolbar_stays_inside_the_window_and_clear_of_its_controls() {
        let d = many("narrow-ünd-a-long-folder-name-to-cut", 3);
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        for w in [300.0, 344.0, 400.0, 440.0, 480.0, 560.0, 620.0, 700.0, 760.0, 900.0, 1018.0, 1400.0] {
            let (prims, hits) = at_width(&mut app, w);
            for h in &hits {
                assert!(h.rect.x >= 0.0 && h.rect.y >= 0.0 && h.rect.x + h.rect.w <= w + 0.01, "{:?} outside a window {w} wide: {:?}", h.action, h.rect);
            }
            // The toolbar between the main area's left edge and the controls.
            let side = if w > 620.0 { 212.0 } else { 12.0 };
            let bar = bar_hits(&hits);
            for h in &bar {
                assert!(h.rect.x >= side - 0.01 && h.rect.x + h.rect.w <= w - 12.0 - CONTROLS + 0.01, "{:?} at {w}: {:?}", h.action, h.rect);
            }
            for (i, a) in bar.iter().enumerate() {
                for b in &bar[i + 1..] {
                    let apart = a.rect.x + a.rect.w <= b.rect.x + 0.01 || b.rect.x + b.rect.w <= a.rect.x + 0.01;
                    assert!(apart, "{:?} over {:?} at {w}", a.action, b.action);
                }
            }
            // The folder's name, whole or cut, from 400 up; between back and
            // forward and the first control.
            // The title is the toolbar's one 15 px text.
            let title = prims.iter().find_map(|p| if let Prim::Text { pos, text, style } = p { (style.size == 15.0 && text.starts_with("nova")).then_some((*pos, *style, text.as_str())) } else { None });
            if w >= 400.0 {
                let ((x, _), st, title) = title.unwrap_or_else(|| panic!("the folder's name at {w}"));
                assert!(title.chars().count() >= 5, "a few letters at {w}: {title}");
                assert!(title.ends_with('…') || w >= 900.0, "cut with an ellipsis at {w}: {title}");
                let end = x + Mono.text_width(title, &st);
                let first = bar.iter().filter(|h| h.rect.x > x).map(|h| h.rect.x).fold(f32::MAX, f32::min);
                assert!(end <= first, "the name clear of the controls at {w}: {end} > {first}");
            }
            let more = hits.iter().any(|h| matches!(h.action, FileAction::Overflow(_)));
            let all_shown = [FileAction::SortMenu, FileAction::ActionMenu, FileAction::AskFolder, FileAction::SetView(View::Dual)].iter().all(|a| hits.iter().any(|h| h.action == *a));
            assert!(more != all_shown, "«»» exactly when something is tucked, at {w}");
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_narrow_window_tucks_into_more_and_its_menu_has_them() {
        let d = many("narrow-more", 3);
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        let (_, hits) = at_width(&mut app, 400.0);
        let Some(FileAction::Overflow(tucked)) = hits.iter().map(|h| h.action.clone()).find(|a| matches!(a, FileAction::Overflow(_))) else { panic!("«»» at 400") };
        assert!(tucked.sort && tucked.views, "sorting and the views go first: {tucked:?}");
        assert!(hits.iter().any(|h| h.action == FileAction::Back || h.action == FileAction::Forward) || !app.panes[0].can_back(), "back and forward stay");
        app.open_overflow_menu((300.0, 50.0), tucked);
        let (_, hits) = at_width(&mut app, 400.0);
        assert!(hits.iter().any(|h| h.action == FileAction::Menu(nova_files::MenuItem::View(View::List))), "the views in the menu");
        for h in hits.iter().filter(|h| matches!(h.action, FileAction::Menu(_))) {
            assert!(h.rect.x >= 0.0 && h.rect.x + h.rect.w <= 400.0, "the menu inside the window: {:?}", h.rect);
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_narrow_search_is_a_magnifier_that_opens_into_a_field() {
        let d = many("narrow-find", 3);
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        let search = |hits: &[FileHit]| hits.iter().find(|h| h.action == FileAction::Field(Focus::Search)).map(|h| h.rect);
        let (prims, hits) = at_width(&mut app, 640.0);
        let glass = search(&hits).expect("the magnifier");
        assert_eq!(glass.w, glass.h, "round: {glass:?}");
        assert!(!texts(&prims).contains(&"Поиск"), "no field, no hint");
        app.focus_search();
        let (prims, hits) = at_width(&mut app, 640.0);
        assert!(search(&hits).unwrap().w > glass.w, "a field once it takes the keys");
        assert!(texts(&prims).contains(&"Поиск"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_search_shows_its_hint_or_the_query() {
        let d = many("bars", 3);
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        let b = body(&mut app);
        assert!(texts(&b.prims).contains(&"Поиск"), "an empty search shows its hint");
        assert!(b.hits.iter().any(|h| matches!(&h.action, FileAction::Crumb { path, .. } if *path == d)), "the path bar's crumbs");
        app.set_query("f001");
        let b = body(&mut app);
        let t = texts(&b.prims);
        assert!(t.contains(&"f001") && !t.contains(&"Поиск"), "the query instead of the hint");
        assert!(b.hits.iter().any(|h| h.action == FileAction::Field(Focus::Search)));
        std::fs::remove_dir_all(d).unwrap();
    }
}
