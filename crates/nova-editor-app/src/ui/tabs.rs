// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tab strip (the kit's `.tabs`/`.tab`): one tab a document, the one
//! shown on a soft plate; a changed document wears a dot where its × is,
//! and the × shows on the tab under the pointer and the one shown.
//! Names shrink with an ellipsis when the tabs do not fit; when even the
//! shortest names do not, the strip shows a run of tabs that holds the one
//! shown, with a chevron on each side that hides more (#819).

use super::{Act, D};
use crate::view::Tab;
use nova_anim::RectF;
use nova_app::Measure;
use nova_paint::Icon;

const X0: f32 = 10.0;
const GAP: f32 = 4.0;
const H: f32 = 26.0;
const PAD: f32 = 10.0;
/// The × (or the dot) after the name.
const MARK: f32 = 16.0;
const NAME_MAX: f32 = 200.0;
const NAME_MIN: f32 = 48.0;
/// A chevron at an end of the strip that has more tabs past it.
const ARROW: f32 = 24.0;

pub(super) fn strip(d: &mut D, tabs: &[Tab], active: usize, r: RectF, m: &mut dyn Measure) {
    let st = d.ts(12.0, 500, d.ink2());
    let names: Vec<String> = tabs.iter().map(|t| t.doc.name()).collect();
    let natural: Vec<f32> = names.iter().map(|n| m.text_width(n, &st).min(NAME_MAX)).collect();
    // The widest name allowed for all tabs to fit, never below NAME_MIN.
    let room = r.w - 2.0 * X0 - tabs.len() as f32 * (2.0 * PAD + 4.0 + MARK + GAP);
    let mut cap = NAME_MAX;
    if natural.iter().sum::<f32>() > room {
        let mut sorted = natural.clone();
        sorted.sort_by(f32::total_cmp);
        let (mut left, mut n) = (room, sorted.len() as f32);
        for w in &sorted {
            if *w * n <= left {
                left -= w;
                n -= 1.0;
            } else {
                break;
            }
        }
        cap = (left / n.max(1.0)).max(NAME_MIN);
    }
    let shown: Vec<String> = names.iter().map(|n| m.ellipsize(n, cap, &st)).collect();
    let widths: Vec<f32> = shown.iter().map(|n| 2.0 * PAD + m.text_width(n, &st) + 4.0 + MARK).collect();
    let (first, end) = run(&widths, active, r.w - 2.0 * X0);
    let y = r.y + (r.h - H) / 2.0;
    let mut x = r.x + X0;
    if first > 0 {
        arrow(d, RectF::new(x, y, ARROW, H), Icon::ChevLeft, first - 1);
        x += ARROW + GAP;
    }
    if end < tabs.len() {
        arrow(d, RectF::new(r.x + r.w - X0 - ARROW, y, ARROW, H), Icon::ChevRight, end);
    }
    let along = tabs.iter().zip(shown).zip(&widths).enumerate();
    for (i, ((tab, shown), &w)) in along.skip(first).take(end - first) {
        let rect = RectF::new(x, y, w, H);
        let on = i == active;
        let hovered = d.hovered(rect);
        if on {
            let c = d.p.hover;
            d.fill("tab", rect, 8.0, c);
        } else if hovered {
            let c = d.p.hover.with_alpha(d.p.hover.a * 0.5);
            d.fill("tab", rect, 8.0, c);
        }
        d.hit(rect, Act::Tab(i));
        let color = if on { d.ink() } else { d.ink2() };
        d.line(x + PAD, y, H, shown, d.ts(12.0, 500, color));
        let mark = RectF::new(x + w - PAD - MARK + 2.0, y + (H - MARK) / 2.0, MARK, MARK);
        let over_mark = d.hovered(mark);
        if hovered || (on && !tab.doc.dirty()) {
            if over_mark {
                let c = d.ink().with_alpha(0.08);
                d.fill("tab-x", mark, 4.0, c);
            }
            d.icon(RectF::new(mark.x + 3.0, mark.y + 3.0, 10.0, 10.0), Icon::Close, color);
            d.hit(mark, Act::CloseTab(i));
        } else if tab.doc.dirty() {
            let dot = RectF::new(mark.x + 5.0, mark.y + 5.0, 6.0, 6.0);
            d.fill("tab-dot", dot, 3.0, color);
            d.hit(mark, Act::CloseTab(i));
        }
        x += w + GAP;
    }
}

/// The tabs `first..end` the strip shows in `room` px: all when they fit,
/// else a run that holds `active`, starting as far left as it can and
/// leaving room for a chevron at each end that has more past it.
fn run(widths: &[f32], active: usize, room: f32) -> (usize, usize) {
    let n = widths.len();
    if n == 0 {
        return (0, 0);
    }
    let active = active.min(n - 1);
    let span = |a: usize, b: usize| widths[a..b].iter().map(|w| w + GAP).sum::<f32>() - GAP;
    if span(0, n) <= room {
        return (0, n);
    }
    // Both chevrons may show; the room they leave is the same for every run,
    // so the run does not jump when a chevron comes or goes.
    let room = room - 2.0 * (ARROW + GAP);
    let mut first = 0;
    while first < active && span(first, active + 1) > room {
        first += 1;
    }
    let mut end = active + 1;
    while end < n && span(first, end + 1) <= room {
        end += 1;
    }
    (first, end)
}

/// A chevron that shows the next hidden tab past its end of the strip.
fn arrow(d: &mut D, r: RectF, icon: Icon, to: usize) {
    if d.hovered(r) {
        let c = d.p.hover.with_alpha(d.p.hover.a * 0.5);
        d.fill("tab-more", r, 8.0, c);
    }
    let c = d.ink2();
    d.icon(RectF::new(r.x + (r.w - 14.0) / 2.0, r.y + (r.h - 14.0) / 2.0, 14.0, 14.0), icon, c);
    d.hit(r, Act::Tab(to));
}

#[cfg(test)]
mod tests {
    use super::super::tests::{frame, tab, texts, Mono};
    use super::super::{body, Act};
    use super::{run, ARROW, GAP};
    use crate::wrap::Glyphs;
    use nova_theme::Mode;

    #[test]
    fn a_changed_tab_wears_a_dot_and_each_closes() {
        let theme = crate::ui::tests::theme();
        let mut tabs = vec![tab("/p/a.rs", "a"), tab("/p/b.rs", "b")];
        tabs[1].doc.buf.type_text("x");
        let mut g = Glyphs::new(7.0);
        let b = body(frame(&mut tabs, &mut g, None), (800.0, 400.0), &theme, Mode::Light, &mut Mono);
        assert!(b.hits.iter().any(|h| h.act == Act::CloseTab(0)), "the shown tab's ×");
        assert!(b.hits.iter().any(|h| h.act == Act::CloseTab(1)), "the dot closes too");
        let t = texts(&b.prims);
        assert!(t.contains(&"a.rs".to_string()) && t.contains(&"b.rs".to_string()));
    }

    #[test]
    fn many_tabs_shrink_their_names() {
        let theme = crate::ui::tests::theme();
        let mut tabs: Vec<_> = (0..12).map(|i| tab(&format!("/p/a_rather_long_file_name_{i}.rs"), "")).collect();
        let mut g = Glyphs::new(7.0);
        let b = body(frame(&mut tabs, &mut g, None), (900.0, 400.0), &theme, Mode::Light, &mut Mono);
        let shown = texts(&b.prims).into_iter().filter(|t| t.starts_with("a_r")).count();
        assert!(shown >= 8, "most tabs fit: {shown}");
        assert!(texts(&b.prims).iter().any(|t| t.ends_with('…')));
    }

    /// #819: twenty-one tabs in a 900 px window, the last one shown.
    #[test]
    fn the_shown_tab_stays_in_the_strip_when_many_do_not_fit() {
        let theme = crate::ui::tests::theme();
        let mut tabs: Vec<_> = (0..21).map(|i| tab(&format!("/tmp/s91b-tab{i:02}.txt"), "")).collect();
        let mut g = Glyphs::new(7.0);
        let w = 900.0;
        for active in [20, 0, 10] {
            let mut f = frame(&mut tabs, &mut g, None);
            f.active = active;
            let b = body(f, (w, 400.0), &theme, Mode::Light, &mut Mono);
            let tab = |i| b.hits.iter().find(|h| h.act == Act::Tab(i) && h.rect.w > ARROW);
            let on = tab(active).unwrap_or_else(|| panic!("tab {active} is in the strip"));
            assert!(on.rect.x >= 0.0 && on.rect.x + on.rect.w <= w, "tab {active} fits: {:?}", on.rect);
            // Every tab drawn is whole and inside the strip.
            for h in b.hits.iter().filter(|h| matches!(h.act, Act::Tab(_))) {
                assert!(h.rect.x >= 0.0 && h.rect.x + h.rect.w <= w, "{:?} at {:?}", h.act, h.rect);
            }
            // A chevron reaches the tabs past each end that hides some.
            let chevrons: Vec<_> = b.hits.iter().filter(|h| matches!(h.act, Act::Tab(_)) && h.rect.w == ARROW).collect();
            match active {
                0 => assert!(chevrons.len() == 1 && chevrons[0].rect.x > w / 2.0, "only the right one"),
                20 => assert!(chevrons.len() == 1 && chevrons[0].rect.x < w / 2.0, "only the left one"),
                _ => assert_eq!(chevrons.len(), 2),
            }
        }
    }

    #[test]
    fn a_run_holds_the_shown_tab() {
        let ws = [100.0; 10];
        let room = 5.0 * 100.0 + 4.0 * GAP;
        assert_eq!(run(&ws, 3, 10.0 * 104.0), (0, 10), "all fit");
        let (first, end) = run(&ws, 0, room);
        assert_eq!(first, 0);
        assert!(end < 10);
        for active in 0..10 {
            let (first, end) = run(&ws, active, room);
            assert!(first <= active && active < end, "{active}: {first}..{end}");
            let used: f32 = (first..end).map(|_| 100.0 + GAP).sum::<f32>() - GAP + 2.0 * (ARROW + GAP);
            assert!(used <= room, "{active}: {first}..{end} is {used}");
        }
        assert_eq!(run(&ws, 9, room).1, 10, "the last shown is at the right end");
        assert_eq!(run(&[], 0, room), (0, 0));
        assert_eq!(run(&[500.0], 0, 100.0), (0, 1), "one tab wider than the strip still shows");
    }
}
