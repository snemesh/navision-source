// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The frame of Settings: the window with its controls, the glass sidebar
//! of sections floating inside it ([`super::sidebar`]), and in the title
//! band back and forward and the section's title over its content.

use super::*;
use std::ops::Range;

/// Width of the sidebar: its rows fit the longest name, set as when
/// selected, with [`set::NAV_PAD`] on both sides.
fn sidebar_width(c: &Ctx, m: &mut dyn Measure) -> f32 {
    let st = c.nav_label(true);
    let widest = SECTIONS.iter().map(|s| m.text_width(s.name(), &st)).fold(0.0, f32::max);
    (set::INSET + 2.0 * set::SIDE_PAD + 2.0 * set::NAV_PAD + set::SIC + set::SIC_GAP + widest).ceil().max(set::SIDEBAR)
}

impl Ctx<'_, '_> {
    /// A section's name in the sidebar, firmer when selected.
    pub(super) fn nav_label(&self, on: bool) -> TextStyle {
        self.ts(set::NAV_TEXT, if on { 600 } else { 400 }, self.text_color())
    }
}

/// What is inside the window at `win`: the sidebar, the section's header
/// (its text ends at `head_end`, before the window's controls) and its page,
/// the sidebar's rows and the page each scrolled as `scrolls` asks when
/// taller than the window ([`super::super::scrolled`]). Returns where they
/// stopped, and the prims of the section’s title and page ([`crate::Parts::page`]).
pub(in super::super) fn body(c: &mut Ctx, v: &SettingsView, win: RectF, head_end: f32, scrolls: Scrolls, m: &mut dyn Measure) -> (Vec<Scrolled>, Range<usize>) {
    let side = sidebar_width(c, m);
    let rows = super::sidebar::sidebar(c, v, win, side, scrolls.sidebar, m);

    // The title band: back and forward when the window keeps a history,
    // the section's title and what it holds, level with the window
    // controls (macOS's toolbar title); the page under it from the same edge.
    let mx = win.x + side + set::PAD_X;
    let mw = win.w - side - 2.0 * set::PAD_X;
    let section = section_of(SectionId::at(v.section()));
    let (crumb, title, lead) = crumb(section, v.subpage());
    let mut tx = mx;
    if let Some(nav) = c.input.settings_nav {
        let b = set::NAV_BTN;
        let by = win.y + (set::TITLEBAR - b) / 2.0;
        // «‹» closes a page open inside the section, as its name in the
        // band does; else back through the sections seen.
        let back = match &crumb {
            Some(Crumb { up, inside: true, .. }) => Some(up.clone()),
            _ => nav.back.then_some(Action::SettingsNav(NavAction::Back)),
        };
        let forward = nav.forward.then_some(Action::SettingsNav(NavAction::Forward));
        for (k, (icon, action)) in [(Icon::ChevLeft, back), (Icon::ChevRight, forward)].into_iter().enumerate() {
            let r = RectF::new(mx + k as f32 * (b + set::NAV_BTN_GAP), by, b, b);
            let on = action.is_some();
            let style = match &action {
                Some(a) if c.hovered(r, a) => PlateStyle { top: c.pal().line, bottom: c.pal().line, ..c.chip(b / 2.0) },
                _ => c.chip(b / 2.0),
            };
            // Not `settings-nav-…`: those are the sidebar's rows, and a plate
            // is drawn by its id (one element for both: drawn with the
            // other's colours, and not put out where it went).
            c.raised(format!("settings-hist-{k}"), r, style, &c.chip_drops());
            let ink = if on { c.text_color().with_alpha(0.8) } else { c.text2().with_alpha(0.35) };
            c.icon(RectF::new(r.x + 7.0, r.y + 7.0, 14.0, 14.0), icon, ink);
            if let Some(action) = action {
                c.hits.push(Hit { rect: r, action });
            }
        }
        tx = mx + 2.0 * b + set::NAV_BTN_GAP + 14.0;
    }
    let from = c.prims.len();
    // One line, as a window's title: «Раздел › Страница» for a page under
    // another, the name, and what it holds after it in grey on the same
    // baseline (a line's baseline sits at its size below its top), cut
    // short before the controls. A long hint gets its own line below the controls.
    let h3 = TextStyle { size: set::H3, weight: 600, color: c.text_color(), mono: false, read: 0, tracking: -0.01, italic: false };
    let ty = win.y + (set::TITLEBAR - set::H3 * 1.3) / 2.0;
    if let Some(Crumb { name, up, .. }) = crumb {
        let sep = TextStyle { weight: 400, color: c.text2(), ..h3 };
        let (nw, sw) = (m.text_width(name, &h3), m.text_width(CRUMB_SEP, &sep));
        // Only when the page's own title still has room after it.
        if tx + nw + sw + set::LEAD_MIN < head_end {
            let r = RectF::new(tx, win.y + (set::TITLEBAR - set::NAV_BTN) / 2.0, nw, set::NAV_BTN);
            let ink = if c.hovered(r, &up) { c.text_color() } else { c.text2() };
            c.text((tx, ty), name, TextStyle { color: ink, ..h3 });
            c.text((tx + nw, ty), CRUMB_SEP, sep);
            c.hits.push(Hit { rect: r, action: up });
            tx += nw + sw;
        }
    }
    let tw = head_end - tx;
    let title = m.ellipsize(title, tw, &h3);
    let lx = tx + m.text_width(&title, &h3) + set::LEAD_GAP;
    c.text((tx, ty), title, h3);
    let ls = c.ts(set::LEAD, 400, c.text2());
    let mut header = set::TITLEBAR;
    if m.text_width(lead, &ls) <= head_end - lx {
        c.text((lx, ty + set::H3 - set::LEAD), lead, ls);
    } else if !lead.is_empty() && mw > 0.0 {
        for line in nova_paint::wrap::ranges(lead, mw, &ls, m) {
            c.text((mx, win.y + header), &lead[line], ls);
            header += set::LEAD * 1.35;
        }
    }

    // Long hints have room above the scrolling viewport.
    let top = win.y + header + set::CONTENT_GAP;
    let bottom = win.y + win.h - set::PAD_BOTTOM;
    let mark = c.mark();
    let view = RectF::new(win.x + side, win.y + header, win.w - side, (win.h - header).max(0.0));
    c.seen = Some((view, scrolls.page.offset + scrolls.page.over));
    v.draw(c, RectF::new(mx, top, mw, bottom - top), m);
    c.seen = None;
    // An open menu is over the page, not part of it: it neither scrolls
    // away nor makes the page longer.
    let menu = c.lift_popup();
    let mut page = c.scrolled(mark, ScrollPart::Page, view, set::PAD_BOTTOM, scrolls.page);
    page.keep = c.keep.take().map(|r| RectF::new(r.x, r.y - view.y, r.w, r.h));
    let turned = from..c.prims.len();
    if let Some(menu) = menu {
        c.drop_popup(menu, view, -(page.offset + scrolls.page.over));
    }
    (vec![rows, page], turned)
}

/// Between the section's name and its page's in the title band.
const CRUMB_SEP: &str = "  ›  ";

/// The section's name over a page under it, and what a press on it does.
struct Crumb {
    name: &'static str,
    up: Action,
    /// The page is open inside the section ([`Subpage`]), not a section of
    /// its own: «‹» closes it too.
    inside: bool,
}

/// What the title band says of `section` showing `sub`: the name to go up
/// to, if any, and the title and the line after it.
fn crumb<'a>(section: &'static dyn Section, sub: Option<Subpage<'a>>) -> (Option<Crumb>, &'a str, &'a str) {
    let (title, lead) = section.heading();
    match (sub, section.parent()) {
        (Some(p), _) => (Some(Crumb { name: section.name(), up: p.up, inside: true }), p.title, p.lead),
        (None, Some(parent)) => (Some(Crumb { name: section_of(parent).name(), up: Action::Settings(SettingsAction::Section(parent.index())), inside: false }), title, lead),
        (None, None) => (None, title, lead),
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    /// Where the text `want` starting inside `area` starts, and how wide
    /// Mono measures it.
    fn text_in(s: &Scene, want: &str, area: RectF) -> (f32, f32, f32) {
        s.prims
            .iter()
            .find_map(|p| match p {
                Prim::Text { pos, text, style } if text == want && area.contains(*pos) => Some((pos.0, pos.1, Mono.text_width(text, style))),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no text {want:?} in {area:?}"))
    }

    /// Every section with a row of the sidebar, in its order.
    fn rows() -> Vec<SectionId> {
        SIDEBAR.iter().flat_map(|g| g.rows.iter().copied()).collect()
    }

    #[test]
    fn the_sidebar_floats_inside_the_window_and_pads_names_evenly() {
        let t = theme();
        for (i, sec) in SECTIONS.iter().enumerate() {
            let lit = sidebar_row(SectionId::at(i));
            if lit == CARD || window_of(SectionId::at(i)) == Window::Assistant {
                continue; // its card is lit instead (sidebar's tests); the Помощник's window has its own
            }
            let (name, l) = (section_of(lit).name(), lit.index());
            let s = scene(&t, view(i));
            let win = plate(&s, "settings").unwrap();
            let side = plate(&s, "settings-side").unwrap();
            let row = plate(&s, &format!("settings-nav-{l}")).unwrap();
            let icon = plate(&s, &format!("settings-nav-ic-{l}")).unwrap();
            let (x, _, w) = text_in(&s, name, row);
            assert_eq!((side.x - win.x, side.y - win.y), (set::INSET, set::INSET), "{name}: the panel inside the edge");
            assert_eq!(side.y + side.h, win.y + win.h - set::INSET);
            assert_eq!(row.x - side.x, set::SIDE_PAD, "{name}: margin from the panel's edge");
            assert_eq!(icon.x - row.x, set::NAV_PAD, "{name}: padding before the icon");
            assert!(row.x + row.w - (x + w) >= set::NAV_PAD, "{name}: padding after the name");
            assert_eq!(text_in(&s, "Настройки", win).0, icon.x, "the title starts at the icons");
            for j in rows().into_iter().filter(|&j| j != lit) {
                assert!(plate(&s, &format!("settings-nav-{}", j.index())).is_none(), "{}: only the chosen row is lit", sec.name());
            }
        }
    }

    #[test]
    fn the_chosen_row_is_lit_with_the_accent_and_the_pointed_at_one_shaded() {
        let t = theme();
        let mut inp = input(&t, &[]);
        let v = view(section::KEYBOARD);
        inp.settings = Some(&v);
        let s = build(&inp, &mut Mono);
        assert_eq!(plate_style(&s, &format!("settings-nav-{}", section::KEYBOARD)).top.with_alpha(1.0), t.accent.chosen[1]);
        let hit = s.hits.iter().find(|h| h.action == Action::Settings(SettingsAction::Section(1))).unwrap().clone();
        assert!(highlights(&hit.action));
        inp.hover = Some(&hit);
        let s = build(&inp, &mut Mono);
        assert_eq!(plate_style(&s, "settings-nav-1").top, t.light.line);
    }

    #[test]
    fn every_row_of_the_sidebar_fits_the_window_on_a_small_screen() {
        let t = theme();
        let last_row = *rows().last().unwrap();
        // From 900 lines up the whole sidebar shows; 1280×720 scrolls it
        // (`the_last_section_is_reached_and_opened_on_720p`).
        for output in [(1440.0, 900.0), (1920.0, 1080.0)] {
            let s = scene_on(&t, output, view(last_row.index()));
            let side = plate(&s, "settings-side").unwrap();
            let last = plate(&s, &format!("settings-nav-{}", last_row.index())).unwrap();
            assert!(last.y + last.h <= side.y + side.h - set::SIDE_PAD, "{output:?}: {} > {}", last.y + last.h, side.y + side.h);
        }
    }

    #[test]
    fn the_title_is_level_with_the_window_controls_and_the_page_starts_at_its_edge() {
        let t = theme();
        let s = scene(&t, view(section::SCREENSHOTS));
        let close = plate(&s, "settings-close").unwrap();
        let win = plate(&s, "settings").unwrap();
        let group = plate(&s, "set-shot-folder-group").unwrap();
        let band = RectF::new(group.x, win.y, win.x + win.w - group.x, set::TITLEBAR);
        let (tx, ty, _) = text_in(&s, "Снимки и запись экрана", band);
        assert!(ty < close.y + close.h && close.y < ty + set::H3 * 1.3, "one band at the top");
        assert_eq!(tx, group.x, "the title starts where the page does");
        assert_eq!(group.y, win.y + set::TITLEBAR + set::CONTENT_GAP, "the page right under the band");
    }

    #[test]
    fn the_title_and_what_it_holds_are_one_line() {
        let t = theme();
        let s = scene(&t, view(section::SCREENSHOTS));
        let win = plate(&s, "settings").unwrap();
        let band = RectF::new(win.x, win.y, win.w, set::TITLEBAR);
        let (title, lead) = section_of(SectionId::at(section::SCREENSHOTS)).heading();
        let (tx, ty, tw) = text_in(&s, title, band);
        let (lx, ly, _) = text_in(&s, lead, band);
        assert_eq!(lx, tx + tw + set::LEAD_GAP, "after the title, not under it");
        assert_eq!(ly + set::LEAD, ty + set::H3, "on the title's baseline");
    }

    #[test]
    fn compact_header_keeps_the_whole_shortcut_hint_above_the_page() {
        let t = theme();
        let v = view(section::SCREENSHOTS);
        let nav = SettingsNav { back: true, ..Default::default() };
        let mut inp = input(&t, &[]);
        inp.settings = Some(&v);
        inp.settings_nav = Some(&nav);
        let s = crate::build_settings(&inp, (760.0, 710.0), 650.0, Scrolls::default(), &mut Mono);
        let group = plate(&s, "set-shot-folder-group").unwrap();
        let (_, lead) = section_of(SectionId::at(section::SCREENSHOTS)).heading();
        let lines: Vec<_> = s.prims.iter().filter_map(|p| match p {
            Prim::Text { pos, text, .. } if pos.0 >= group.x && pos.1 >= set::TITLEBAR && pos.1 < group.y => Some(text.trim()),
            _ => None,
        }).collect();
        assert_eq!(lines.join(" "), lead);
    }

    #[test]
    fn in_a_short_window_the_page_and_the_sidebar_scroll() {
        let t = theme();
        let v = view(section::KEYBOARD);
        let mut inp = input(&t, &[]);
        inp.settings = Some(&v);
        let size = (900.0, 360.0);
        let s = crate::build_settings(&inp, size, 800.0, Scrolls::default(), &mut Mono);
        let page = *s.scroll(ScrollPart::Page).unwrap();
        let side = *s.scroll(ScrollPart::Sidebar).unwrap();
        assert!(page.max > 0.0 && side.max > 0.0, "Клавиатура and the sidebar are taller than 360 px: {page:?} {side:?}");
        let last = *rows().last().unwrap();
        let row = Action::Settings(SettingsAction::Section(last.index()));
        assert!(!s.hits.iter().any(|h| h.action == row), "the last section's row is below the window");
        let far = Scrolls { page: ScrollAsk { offset: f32::MAX, over: 0.0 }, sidebar: ScrollAsk { offset: f32::MAX, over: 0.0 } };
        let s = crate::build_settings(&inp, size, 800.0, far, &mut Mono);
        let hit = s.hits.iter().find(|h| h.action == row).expect("scrolled into sight");
        assert!(hit.rect.y + hit.rect.h <= side.view.y + side.view.h);
        assert_eq!(s.scroll(ScrollPart::Page).unwrap().offset, page.max, "the page to its end");
        // The title band stays: the page goes under it, not over.
        let band = s.hits.iter().filter(|h| h.rect.y < set::TITLEBAR && h.rect.x >= page.view.x).count();
        assert_eq!(band, 0, "nothing of the page takes a press in the title band");
    }

    /// On 1280×720 the sidebar is taller than the window: its last row scrolls into sight, presses, and
    /// opened, is kept in sight lit, with its page's buttons whole.
    #[test]
    fn the_last_section_is_reached_and_opened_on_720p() {
        let t = theme();
        let output: (f32, f32) = (1280.0, 720.0);
        let last = *rows().last().unwrap();
        let row = Action::Settings(SettingsAction::Section(last.index()));
        let first = view(section::APPEARANCE);
        let mut inp = input(&t, &[]);
        inp.settings = Some(&first);
        // The window as `test_window` makes it on this screen: 52vw wide, the screen less 140 px tall.
        let size = ((output.0 * 0.52).round(), output.1 - 140.0);
        let s = crate::build_settings(&inp, size, 800.0, Scrolls::default(), &mut Mono);
        let side = *s.scroll(ScrollPart::Sidebar).unwrap();
        assert!(side.max > 0.0, "on 720p the sidebar scrolls: {side:?}");
        let far = Scrolls { sidebar: ScrollAsk { offset: f32::MAX, over: 0.0 }, ..Scrolls::default() };
        let s = crate::build_settings(&inp, size, 800.0, far, &mut Mono);
        let hit = s.hits.iter().find(|h| h.action == row).expect("the last row scrolled into sight takes a press");
        assert!(hit.rect.y >= side.view.y && hit.rect.y + hit.rect.h <= side.view.y + side.view.h, "whole in the view: {hit:?}");
        // Opened (its name, a search): the open row asks to be kept in sight.
        let opened = view(last.index());
        inp.settings = Some(&opened);
        let s = crate::build_settings(&inp, size, 800.0, Scrolls::default(), &mut Mono);
        let side = *s.scroll(ScrollPart::Sidebar).unwrap();
        let keep = side.keep.expect("the open row is kept in sight");
        let offset = (keep.y + keep.h - side.view.h + set::SIDE_PAD).clamp(0.0, side.max);
        let s = crate::build_settings(&inp, size, 800.0, Scrolls { sidebar: ScrollAsk { offset, over: 0.0 }, ..Scrolls::default() }, &mut Mono);
        let lit = plate(&s, &format!("settings-nav-{}", last.index())).unwrap();
        assert!(lit.y >= side.view.y && lit.y + lit.h <= side.view.y + side.view.h, "the open row is lit in sight: {lit:?} in {:?}", side.view);
        let page = *s.scroll(ScrollPart::Page).unwrap();
        let buttons: Vec<_> = s.hits.iter().filter(|h| h.rect.x >= page.view.x && !matches!(h.action, Action::SettingsNav(_) | Action::Settings(SettingsAction::Close))).collect();
        assert!(!buttons.is_empty(), "its buttons are there");
        for b in buttons {
            assert!(b.rect.x >= page.view.x && b.rect.x + b.rect.w <= page.view.x + page.view.w, "a button whole across the page: {b:?}");
        }
    }

    #[test]
    fn clipped_sidebar_section_keeps_its_spoken_name() {
        let t = theme();
        let section_view = view(section::WIFI);
        let mut inp = input(&t, &[]);
        inp.settings = Some(&section_view);
        let size = (760.0, 500.0);
        let make = |offset| {
            let scrolls = Scrolls { sidebar: ScrollAsk { offset, over: 0.0 }, ..Scrolls::default() };
            crate::build_settings(&inp, size, 800.0, scrolls, &mut Mono)
        };
        let full = make(0.0);
        let side = full.scroll(ScrollPart::Sidebar).unwrap().view;
        let action = Action::Settings(SettingsAction::Section(section::WIFI));
        let row = full.hits.iter().find(|h| h.action == action).unwrap().rect;
        let clipped = make(row.y + row.h - side.y - 3.0);
        let hit = clipped.hits.iter().find(|h| h.action == action).unwrap();
        assert_eq!(hit.rect.h, 3.0);
        let (_, label) = crate::chrome::access::describe(&clipped, hit.rect, &action).unwrap();
        assert_eq!(label, section_of(SectionId::Wifi).name());
    }

    /// The band of `s` right of the sidebar, and what in it takes a press.
    fn title_band(s: &Scene) -> (RectF, Vec<Action>) {
        let win = plate(s, "settings").unwrap();
        let side = plate(s, "settings-side").unwrap();
        let band = RectF::new(side.x + side.w, win.y, win.x + win.w - side.x - side.w, set::TITLEBAR);
        (band, s.hits.iter().filter(|h| band.contains((h.rect.x + 1.0, h.rect.y + 1.0))).map(|h| h.action.clone()).collect())
    }

    #[test]
    fn a_page_under_a_section_says_section_then_page_and_the_section_goes_back() {
        let t = theme();
        let s = scene(&t, view(section::SHORTCUTS));
        let (band, presses) = title_band(&s);
        let (kx, _, kw) = text_in(&s, "Клавиатура", band);
        let (title, _) = section_of(SectionId::Shortcuts).heading();
        let (tx, _, _) = text_in(&s, title, band);
        assert!(tx > kx + kw, "«Клавиатура › {title}»");
        assert!(presses.contains(&Action::Settings(SettingsAction::Section(section::KEYBOARD))), "the parent's name opens it: {presses:?}");
        let s = scene(&t, view(section::KEYBOARD));
        assert!(!title_band(&s).1.iter().any(|a| matches!(a, Action::Settings(SettingsAction::Section(_)))), "a section of the sidebar: its title alone");
    }

    #[test]
    fn the_dictionary_is_a_page_inside_dictation_and_back_closes_it() {
        let t = theme();
        let dict = DictView { open: true, ..Default::default() };
        let v: SettingsView<'static> = super::super::voice::tests::sample(dict).into();
        let nav = SettingsNav { back: true, ..Default::default() };
        let mut inp = input(&t, &[]);
        inp.settings = Some(&v);
        inp.settings_nav = Some(&nav);
        let s = build(&inp, &mut Mono);
        let (band, presses) = title_band(&s);
        let (dx, _, dw) = text_in(&s, "Диктовка", band);
        assert!(text_in(&s, "Словарь", band).0 > dx + dw, "«Диктовка › Словарь»");
        let close = Action::from(DictAction::Close);
        assert_eq!(presses.iter().filter(|a| **a == close).count(), 2, "«‹» and «Диктовка» close it: {presses:?}");
        assert!(!presses.contains(&Action::SettingsNav(NavAction::Back)), "«‹» goes up out of the page first");
        assert!(!texts(&s).iter().any(|t| t.contains("‹ ")), "no button of its own over the page");
    }

    #[test]
    fn section_icons_are_in_color() {
        let t = theme();
        let s = scene(&t, view(0));
        let tops: Vec<(SectionId, Color)> = rows().into_iter().map(|id| (id, plate_style(&s, &format!("settings-nav-ic-{}", id.index())).top)).collect();
        assert!(!tops.iter().any(|(_, c)| *c == t.accent.slate[0]), "grey reads as switched off");
        let of = |id: SectionId| tops.iter().find(|(i, _)| *i == id).unwrap().1;
        assert_ne!(of(SectionId::Keyboard), of(SectionId::Screenshots), "Клавиатура and Снимки экрана differ");
    }
}
