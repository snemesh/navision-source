// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window's tabs in its title bar, where the title is while it has one:
//! a groove across the bar as the segments of Settings have, the shown tab
//! a Liquid Glass plate in it that slides to the next one shown, the
//! others a label each (a faint plate under the pointer, a hairline
//! between them), a × on the tab under the pointer; then a round «+» for a
//! new tab beside the window's controls, the same glass as theirs. Each
//! tab is a window of its own ([`nova_core::Desktop::tabs`]); the
//! compositor lays them out with [`tab_bar`] too, to tell where a dragged
//! tab goes. Tabs never shrink below [`TAB_MIN`]: when that many do not fit,
//! the groove shows a run of them around the one shown, with a chevron at
//! each end that shows the next hidden tab there, as the Editor's tabs do
//! (#964).

use super::*;
use super::window::controls_width;
use crate::chrome::TITLEBAR_H;
use nova_paint::{Thin, GROOVE_INSET};

/// The groove's height: a little over the window's round controls (28),
/// so the plate in it is as tall as a label wants.
const GROOVE_H: f32 = 32.0;
/// From the frame's left edge to the groove.
const LEFT: f32 = 10.0;
/// From the «+» to the window's controls.
const GAP: f32 = 8.0;
/// The widest a tab grows while there is room: the bar past the groove
/// stays free to move the window by.
const TAB_MAX: f32 = 200.0;
/// The narrowest a tab gets: room for a short name and its number
/// («NovaOS 12»), and for its × without covering it (#964).
pub(crate) const TAB_MIN: f32 = 100.0;
/// A chevron at an end of the groove that has hidden tabs past it.
const ARROW: f32 = 24.0;
/// The bar kept free before the «+» however many tabs there are, to take
/// the window by (a press on a tab shows it, a drag tears it off).
const GRAB: f32 = 56.0;
const CLOSE: f32 = 16.0;
/// The × from its tab's left end.
const CLOSE_IN: f32 = 6.0;
/// Between the label and the room of the × at either end.
const PAD: f32 = 4.0;
/// The hairline between two tabs, neither shown nor under the pointer.
const DIVIDER_H: f32 = 14.0;

/// One tab as the title bar shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct TabInfo {
    pub id: WindowId,
    /// The window's title; empty: the app's name.
    pub title: String,
}

/// Where the parts of a title bar with `n` tabs go.
#[derive(Debug, Clone, PartialEq)]
pub struct TabBar {
    /// The groove the tabs lie in.
    pub groove: RectF,
    /// Each tab: its share of the groove, as tall as the plate in it.
    pub tabs: Vec<RectF>,
    /// The × of each tab, at its left end as on macOS.
    pub closes: Vec<RectF>,
    pub plus: RectF,
    /// The chevrons at the groove's ends while tabs past them are hidden:
    /// where each is and the tab it shows. A hidden tab is as narrow as
    /// nothing, at the end of the run it is past.
    pub more: [Option<(RectF, usize)>; 2],
}

impl TabBar {
    /// Which place among the tabs the point `x` falls to: where a tab
    /// dragged along the bar goes.
    pub fn slot_at(&self, x: f32) -> usize {
        self.tabs.iter().filter(|r| x > r.x + r.w / 2.0).count().min(self.tabs.len().saturating_sub(1))
    }
}

/// The title bar of `n` tabs over `frame` with its last tab shown: see
/// [`tab_bar_showing`].
pub fn tab_bar(theme: &Theme, frame: RectF, n: usize) -> TabBar {
    tab_bar_showing(theme, frame, n, n.saturating_sub(1))
}

/// The groove, tabs, their × and the «+» of a title bar over `frame`, tab
/// `shown` of `n` shown: the tabs alike, as wide as [`TAB_MAX`] while they
/// fit (they keep their places as titles change), the groove around them,
/// at most up to [`GRAB`] before the «+» by the controls. Not below
/// [`TAB_MIN`]: then a run of them around `shown` ([`run`]) and chevrons.
pub fn tab_bar_showing(theme: &Theme, frame: RectF, n: usize, shown: usize) -> TabBar {
    let control = theme.shell.window_control;
    let plus = RectF::new(frame.x + frame.w - controls_width(theme) - GAP - control, frame.y + (TITLEBAR_H - control) / 2.0, control, control);
    let x = frame.x + LEFT;
    let n = n.max(1);
    let room = (plus.x - GRAB - x - 2.0 * GROOVE_INSET).max(0.0);
    let (first, end, w) = run(room, n, shown.min(n - 1));
    let arrows = if end - first < n { ARROW } else { 0.0 };
    let groove = RectF::new(x, frame.y + (TITLEBAR_H - GROOVE_H) / 2.0, w * (end - first) as f32 + 2.0 * arrows + 2.0 * GROOVE_INSET, GROOVE_H);
    let h = GROOVE_H - 2.0 * GROOVE_INSET;
    let (y, start) = (groove.y + GROOVE_INSET, groove.x + GROOVE_INSET + arrows);
    let stop = start + w * (end - first) as f32;
    let tabs: Vec<RectF> = (0..n)
        .map(|i| match i {
            _ if i < first => RectF::new(start, y, 0.0, h),
            _ if i >= end => RectF::new(stop, y, 0.0, h),
            _ => RectF::new(start + (i - first) as f32 * w, y, w, h),
        })
        .collect();
    let closes = tabs.iter().map(|r| RectF::new(r.x + CLOSE_IN, r.y + (h - CLOSE) / 2.0, CLOSE.min(r.w), CLOSE)).collect();
    let more = [(first > 0).then(|| (RectF::new(start - ARROW, y, ARROW, h), first - 1)), (end < n).then(|| (RectF::new(stop, y, ARROW, h), end))];
    TabBar { groove, tabs, closes, plus, more }
}

/// Which of `n` tabs fit in `room` px with `shown` among them, and how wide
/// each is: `first..end`. All while each can be [`TAB_MIN`] wide; else as
/// many as fit beside two chevrons, `shown` in their middle (so a chevron
/// moves the run by one tab, either way), the run kept inside `0..n`.
fn run(room: f32, n: usize, shown: usize) -> (usize, usize, f32) {
    if room >= n as f32 * TAB_MIN {
        return (0, n, (room / n as f32).min(TAB_MAX));
    }
    let room = (room - 2.0 * ARROW).max(0.0);
    let k = ((room / TAB_MIN) as usize).clamp(1, n);
    let first = shown.saturating_sub(k / 2).min(n - k);
    (first, first + k, room / k as f32)
}

/// The tabs of `w` in its title bar, for a window with more than one.
/// `fg`, `fg2`: the title's colours.
pub(super) fn draw(c: &mut Ctx, w: &WinInfo, fg: Color, fg2: Color, m: &mut dyn Measure) {
    let theme = c.input.theme;
    let drop = w.tab_drop;
    let shown = w.tabs.iter().position(|t| t.id == w.id);
    let bar = drop.map_or_else(|| tab_bar_showing(theme, w.frame, w.tabs.len(), shown.unwrap_or(0)), |d| d.bar(theme, w.frame, w.tabs.len()));
    // A terminal's title bar is dark whatever the theme.
    let dark = is_terminal(&w.app_id);
    let id = w.id.0;
    let key = format!("w{id}-tabs");
    let groove = Thin::groove(GROOVE_H, None, &c.ground(dark));
    c.prims.extend(groove.prims(&format!("{key}-track"), bar.groove));
    let hovered: Vec<bool> = w.tabs.iter().zip(bar.tabs.iter().zip(&bar.closes)).map(|(t, (r, x))| c.hovered(*r, &Action::Tab(t.id)) || c.hovered(*x, &Action::CloseTab(t.id))).collect();
    if let Some(d) = &drop {
        super::tab_drop::plates(c, &key, d, &bar, dark);
    } else if let Some(i) = shown {
        // The shown tab's plate, where it is on its way to it.
        c.slides.push((key.clone(), i));
        let at = c.input.slides.iter().find(|(k, _)| *k == key).map(|(_, at)| *at);
        c.chosen_plate(&key, i, at, &bar.tabs, Tint::Clear, dark);
    }
    let names = labels(w);
    let h = bar.tabs[0].h;
    // Same weight shown or not, so a label never changes width.
    let (size, weight) = (12.5, 500);
    let plated = |j: usize| drop.as_ref().map_or(shown == Some(j), |d| super::tab_drop::lit(d, j));
    for (i, (tab, (r, x))) in w.tabs.iter().zip(bar.tabs.iter().zip(&bar.closes)).enumerate() {
        // A tab hidden past a chevron.
        if r.w < 1.0 {
            continue;
        }
        let on = plated(i);
        // The tab coming in is named once the drop has spread over it.
        let coming = drop.filter(|d| d.to == i).map(|d| d.label());
        let hovered_i = hovered[i] && coming.is_none();
        if hovered[i] && !on {
            let plate = c.segment_plate(h, Tint::Clear, true, dark);
            c.lay(format!("{key}-{i}"), *r, &plate);
        }
        // A hairline before it, where neither neighbour has a plate.
        let lit = |j: usize| plated(j) || hovered[j];
        if i > 0 && !lit(i) && !lit(i - 1) {
            let line = RectF::new(r.x - 0.5, r.y + (h - DIVIDER_H) / 2.0, 1.0, DIVIDER_H);
            let ink = fg2.with_alpha(0.22);
            c.plate(format!("{key}-line{i}"), line, PlateStyle::fill(0.5, ink, ink));
        }
        let style = c.ts(size, weight, if on || hovered[i] { fg } else { fg2 }.with_alpha(coming.unwrap_or(1.0)));
        // The label in the middle, clear of the × at either end while it
        // shows: a narrow tab keeps all of its room for the words.
        let edge = if hovered_i { CLOSE_IN + CLOSE + PAD } else { 2.0 * PAD };
        let text = shorten(&names[i], (r.w - 2.0 * edge).max(0.0), &style, m);
        let tw = m.text_width(&text, &style);
        c.text((r.x + (r.w - tw) / 2.0, r.y + (h - size * 1.3) / 2.0 - 0.5), text, style);
        if hovered_i {
            let (over, _) = c.touch(*x, &Action::CloseTab(tab.id));
            if over {
                let fill = fg.with_alpha(0.14);
                c.plate(format!("{key}-x{i}"), *x, PlateStyle::fill(CLOSE / 2.0, fill, fill));
            }
            let g = 8.0;
            c.icon(RectF::new(x.x + (CLOSE - g) / 2.0, x.y + (CLOSE - g) / 2.0, g, g), Icon::Close, if over { fg } else { fg2 }.with_alpha(1.0));
        }
    }
    for (side, more) in bar.more.iter().enumerate() {
        let Some((r, to)) = *more else { continue };
        let Some(tab) = w.tabs.get(to) else { continue };
        let action = Action::ShowTab(tab.id, side == 1);
        let (over, _) = c.touch(r, &action);
        if over {
            let plate = c.segment_plate(h, Tint::Clear, true, dark);
            c.lay(format!("{key}-more{side}"), r, &plate);
        }
        let g = 12.0;
        let icon = if side == 0 { Icon::ChevLeft } else { Icon::ChevRight };
        c.icon(RectF::new(r.x + (r.w - g) / 2.0, r.y + (r.h - g) / 2.0, g, g), icon, if over { fg } else { fg2 }.with_alpha(1.0));
    }
    let plus = bar.plus;
    let action = Action::NewTab(w.id);
    let (over, press) = c.touch(plus, &action);
    c.glass_round(format!("w{id}-tab-new"), plus, dark, over, press);
    let g = 12.0;
    c.icon(RectF::new(plus.x + (plus.w - g) / 2.0, plus.y + (plus.h - g) / 2.0, g, g), Icon::Plus, if over { fg } else { fg2 }.with_alpha(1.0));
    if let Some(d) = &drop {
        super::tab_drop::flying(c, &key, d, &bar, w.frame, dark);
    }
}

/// `name` cut to `room` px, its number kept: «r11 папка 12» is «r11 п… 12»,
/// not «r11 папк…», for the number tells tabs of one title apart (#964).
fn shorten(name: &str, room: f32, style: &TextStyle, m: &mut dyn Measure) -> String {
    if m.text_width(name, style) <= room {
        return name.to_owned();
    }
    let number = name.rsplit_once(' ').filter(|(head, n)| !head.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    match number {
        Some((head, n)) => {
            let tail = format!(" {n}");
            let left = room - m.text_width(&tail, style);
            if left <= 0.0 {
                return m.ellipsize(name, room, style);
            }
            format!("{}{tail}", m.ellipsize(head, left, style))
        }
        None => m.ellipsize(name, room, style),
    }
}

/// What each tab of `w` is called: its title (the app's name without
/// one), a title that repeats numbered from its second tab on («NovaOS»,
/// «NovaOS 2»): tabs in one folder are told apart.
fn labels(w: &WinInfo) -> Vec<String> {
    let names: Vec<String> = w.tabs.iter().map(|t| if t.title.is_empty() { app_name(&w.app_id) } else { t.title.clone() }).collect();
    names
        .iter()
        .enumerate()
        .map(|(i, n)| match names[..i].iter().filter(|m| *m == n).count() {
            0 => n.clone(),
            k => format!("{n} {}", k + 1),
        })
        .collect()
}

/// What a press on the tabs of `w` does, over its title bar's grab.
pub(super) fn hits(c: &mut Ctx, w: &WinInfo) {
    let shown = w.tabs.iter().position(|t| t.id == w.id).unwrap_or(0);
    let bar = tab_bar_showing(c.input.theme, w.frame, w.tabs.len(), shown);
    for (tab, (r, x)) in w.tabs.iter().zip(bar.tabs.iter().zip(&bar.closes)).filter(|(_, (r, _))| r.w >= 1.0) {
        c.hits.push(Hit { rect: *r, action: Action::Tab(tab.id) });
        c.hits.push(Hit { rect: *x, action: Action::CloseTab(tab.id) });
    }
    for (side, (r, to)) in bar.more.iter().enumerate().filter_map(|(i, m)| Some((i, (*m)?))) {
        if let Some(tab) = w.tabs.get(to) {
            c.hits.push(Hit { rect: r, action: Action::ShowTab(tab.id, side == 1) });
        }
    }
    c.hits.push(Hit { rect: bar.plus, action: Action::NewTab(w.id) });
}

#[cfg(test)]
mod tests {
    use super::super::testkit::{input, plate, theme, win, Mono};
    use super::*;

    fn tabbed() -> WinInfo {
        let mut w = win(2, true);
        w.tabs = vec![TabInfo { id: WindowId(1), title: "~/projects/NovaOS".into() }, TabInfo { id: WindowId(2), title: "cargo build".into() }];
        w
    }

    #[test]
    fn tabs_share_the_groove_up_to_the_new_tab_button() {
        let t = theme();
        let f = RectF::new(0.0, 0.0, 800.0, 500.0);
        // As many as fit at their least width; more are #964's.
        for n in [2, 3, 5] {
            let bar = tab_bar(&t, f, n);
            assert_eq!(bar.tabs.len(), n);
            let (first, last) = (bar.tabs[0], bar.tabs[n - 1]);
            assert!((first.x - (bar.groove.x + GROOVE_INSET)).abs() < 0.01 && (last.x + last.w - (bar.groove.x + bar.groove.w - GROOVE_INSET)).abs() < 0.01, "the tabs fill the groove");
            assert!(bar.tabs.iter().all(|r| (r.w - first.w).abs() < 0.01), "alike");
            assert!(bar.groove.x + bar.groove.w < bar.plus.x, "the «+» after the groove");
            assert!(bar.plus.x + bar.plus.w <= f.w - controls_width(&t), "and clear of the controls");
            for (r, x) in bar.tabs.iter().zip(&bar.closes) {
                assert!(x.x >= r.x && x.x + x.w <= r.x + r.w && x.y >= r.y && x.y + x.h <= r.y + r.h, "each × inside its tab");
            }
        }
        assert_eq!(tab_bar(&t, f, 2).plus, tab_bar(&t, f, 5).plus, "the «+» keeps its place");
        assert_eq!(tab_bar(&t, f, 2).tabs[0].w, TAB_MAX, "as wide as they may while there is room");
        for n in [2, 3, 12] {
            let bar = tab_bar(&t, f, n);
            assert!(bar.plus.x - (bar.groove.x + bar.groove.w) >= GRAB - 0.01, "the bar before the «+» is free to move the window by");
            assert!(bar.tabs[0].w <= TAB_MAX);
        }
    }

    #[test]
    fn a_dragged_tab_falls_to_the_slot_under_it() {
        let bar = tab_bar(&theme(), RectF::new(0.0, 0.0, 900.0, 500.0), 3);
        assert_eq!(bar.slot_at(0.0), 0);
        assert_eq!(bar.slot_at(bar.tabs[1].x + 5.0), 1, "past the middle of the first");
        assert_eq!(bar.slot_at(10_000.0), 2, "the last place at most");
    }

    #[test]
    fn a_window_with_tabs_shows_them_instead_of_its_title() {
        let t = theme();
        let ws = [tabbed()];
        let s = build(&input(&t, &ws), &mut Mono);
        let f = ws[0].frame;
        // The words in the window's title bar.
        let texts: Vec<&str> = s
            .prims
            .iter()
            .filter_map(|p| match p {
                Prim::Text { text, pos, .. } if pos.1 >= f.y && pos.1 < f.y + TITLEBAR_H && pos.0 >= f.x && pos.0 < f.x + f.w => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["~/projects/NovaOS", "cargo build"], "the tabs, no title");
        assert!(plate(&s, "w2-tabs-1").is_some(), "the shown tab has the plate");
        assert!(plate(&s, "w2-tabs-0").is_none(), "the other is a label");
        assert!(s.slides.contains(&("w2-tabs".to_owned(), 1)), "the plate slides to the next one shown");
        assert!(!s.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::Close, rect, .. } if rect.y < f.y + TITLEBAR_H && rect.x < f.x + f.w / 2.0)), "no × until the pointer is on a tab");
        // Its tabs take presses over the title bar; the bar still drags.
        let bar = tab_bar(&t, ws[0].frame, 2);
        let at = |r: RectF| s.hit_test(r.x + r.w / 2.0, r.y + r.h / 2.0).cloned();
        assert_eq!(at(bar.tabs[0]), Some(Action::Tab(WindowId(1))), "the middle of a tab picks it");
        assert_eq!(at(bar.closes[1]), Some(Action::CloseTab(WindowId(2))));
        assert_eq!(at(bar.plus), Some(Action::NewTab(WindowId(2))));
        assert_eq!(s.hit_test(bar.groove.x + 2.0, f.y + 3.0), Some(&Action::Grab(WindowId(2))), "the bar around the groove moves the window");
    }

    #[test]
    fn tabs_of_one_title_are_numbered() {
        let mut w = tabbed();
        w.tabs = ["NovaOS", "NovaOS", "", "NovaOS"].iter().enumerate().map(|(i, t)| TabInfo { id: WindowId(i as u64 + 1), title: (*t).into() }).collect();
        w.app_id = "foot".into();
        let name = app_name("foot");
        assert_eq!(labels(&w), ["NovaOS".to_owned(), "NovaOS 2".into(), name, "NovaOS 3".into()]);
    }

    /// #964: many tabs or a narrow window — the tabs keep a width to read
    /// them by, the one shown among them, chevrons to the hidden ones.
    #[test]
    fn many_tabs_keep_their_width_and_the_shown_one() {
        let t = theme();
        for (n, width) in [(16, 1521.0), (20, 760.0), (50, 1521.0), (50, 760.0), (3, 300.0)] {
            let f = RectF::new(0.0, 0.0, width, 500.0);
            for shown in [0, n / 2, n - 1] {
                let bar = tab_bar_showing(&t, f, n, shown);
                let seen: Vec<usize> = (0..n).filter(|&i| bar.tabs[i].w > 0.0).collect();
                assert!(seen.contains(&shown), "{n} in {width}: tab {shown} is in the bar");
                assert!(seen.windows(2).all(|p| p[1] == p[0] + 1), "one run");
                for &i in &seen {
                    assert!(bar.tabs[i].w >= TAB_MIN - 0.01 || seen.len() == 1, "{n} in {width}: tab {i} {}", bar.tabs[i].w);
                    assert!(bar.tabs[i].x >= bar.groove.x && bar.tabs[i].x + bar.tabs[i].w <= bar.groove.x + bar.groove.w + 0.01);
                }
                assert!(bar.groove.x + bar.groove.w < bar.plus.x, "the «+» after the groove");
                let (first, last) = (seen[0], seen[seen.len() - 1]);
                assert_eq!(bar.more[0].map(|(_, to)| to), first.checked_sub(1), "the left chevron shows the tab before the run");
                assert_eq!(bar.more[1].map(|(_, to)| to), (last + 1 < n).then_some(last + 1), "the right one the tab after it");
                // A chevron moves the run by one tab, either way.
                if let (Some((_, to)), true) = (bar.more[1], seen.len() > 1) {
                    let next = tab_bar_showing(&t, f, n, to);
                    assert!(next.tabs[to].w > 0.0 && next.tabs[last].w > 0.0, "the right chevron keeps the last tab seen in sight");
                }
            }
        }
        let f = RectF::new(0.0, 0.0, 800.0, 500.0);
        assert_eq!(tab_bar_showing(&t, f, 3, 1), tab_bar(&t, f, 3), "few tabs lie alike whichever is shown");
        assert!(tab_bar(&t, f, 3).more.iter().all(Option::is_none), "no chevrons while all fit");
    }

    #[test]
    fn a_narrow_tab_keeps_its_number() {
        let t = theme();
        let mut w = tabbed();
        w.frame = RectF::new(0.0, 200.0, 760.0, 500.0);
        w.input = w.frame;
        w.tabs = (0..20).map(|i| TabInfo { id: WindowId(i + 1), title: "r11 папка с длинным именем".into() }).collect();
        w.id = WindowId(13);
        let ws = [w];
        let s = build(&input(&t, &ws), &mut Mono);
        let texts: Vec<&str> = s.prims.iter().filter_map(|p| match p { Prim::Text { text, pos, .. } if pos.1 >= 200.0 && pos.1 < 200.0 + TITLEBAR_H => Some(text.as_str()), _ => None }).collect();
        assert!(texts.len() >= 3, "several tabs show: {texts:?}");
        assert!(texts.iter().all(|t| t.chars().count() > 4), "no tab is only «…»: {texts:?}");
        assert!(texts.iter().any(|t| t.ends_with(" 13")), "the shown tab's number stays: {texts:?}");
        assert!(texts.iter().all(|t| t.starts_with("r11") && (t.ends_with('…') || t.chars().last().is_some_and(|c| c.is_ascii_digit()))), "{texts:?}");
        // The chevrons show the hidden tabs; they are named.
        let more: Vec<_> = s.hits.iter().filter(|h| matches!(h.action, Action::ShowTab(..))).collect();
        assert_eq!(more.len(), 2, "hidden tabs on both sides");
        assert!(more.iter().any(|h| matches!(h.action, Action::ShowTab(_, false))) && more.iter().any(|h| matches!(h.action, Action::ShowTab(_, true))));
        assert!(!s.hits.iter().any(|h| matches!(h.action, Action::Tab(_)) && h.rect.w < 1.0), "no press on a hidden tab");
    }

    #[test]
    fn one_tab_is_a_plain_title() {
        let t = theme();
        let ws = [win(1, true)];
        let s = build(&input(&t, &ws), &mut Mono);
        assert!(!s.hits.iter().any(|h| matches!(h.action, Action::Tab(_) | Action::NewTab(_))));
    }
}
