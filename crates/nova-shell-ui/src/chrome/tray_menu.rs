// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A tray icon's menu (a right click on the icon): the program's dbusmenu
//! lines in the kit's context menu (`#fctx`) — a panel of the menus'
//! frosted glass ([`Frost`], as Files has it) under the icon, the lines
//! between separators parted by etched hairlines, 36 px lines that light
//! up under the pointer. A line with a submenu shows a chevron and
//! opens its column beside its own; checkmarks and radio buttons sit before
//! the label, a disabled line is pale and takes no click.

use super::*;
use nova_paint::Frost;
use nova_tray::{Menu, MenuItem, Toggle};

/// The menu shown, on the output of its icon.
#[derive(Debug, Clone, Copy)]
pub struct TrayMenuView<'a> {
    /// The icon it belongs to ([`Action::Tray`]); 0 when its program has
    /// none (a pin's own lines only).
    pub item: u64,
    /// Opened from a pin ([`Action::Pin`]): it opens under the pin, with
    /// NovaOS's lines of the pin before the program's.
    pub pin: Option<usize>,
    pub menu: &'a Menu,
    /// The submenus open, by the id of the line that opened each.
    pub open: &'a [i32],
}

/// Panel padding, group padding, line height, gaps; the hairline between
/// groups lies in the middle of their gap.
mod g {
    pub const PAD: f32 = 6.0;
    pub const GROUP_PAD: f32 = 0.0;
    pub const ROW: f32 = 36.0;
    /// The least a line shrinks to when a long menu must fit the screen.
    pub const MIN_ROW: f32 = 24.0;
    pub const ROW_GAP: f32 = 1.0;
    pub const GROUP_GAP: f32 = 11.0;
    /// Words inside a line.
    pub const INSET: f32 = 12.0;
    pub const MIN_W: f32 = 220.0;
    pub const MAX_W: f32 = 380.0;
    /// The toggle's column before the labels, when a column has toggles.
    pub const MARK: f32 = 16.0 + 10.0;
    /// Between the bar and the menu, and from the screen's edges.
    pub const MARGIN: f32 = 8.0;
}

/// The lines of a column split at the separators, empty groups left out.
fn groups(items: &[MenuItem]) -> Vec<&[MenuItem]> {
    items.split(|i| i.separator).filter(|g| !g.is_empty()).collect()
}

/// A column's size: its width, and its height with `row`-high lines.
fn size(items: &[MenuItem], row: f32, m: &mut dyn Measure, label: &TextStyle, small: &TextStyle) -> (f32, f32) {
    let marks = items.iter().any(|i| i.toggle != Toggle::None);
    let widest = items
        .iter()
        .filter(|i| !i.separator)
        .map(|i| {
            let right = if i.opens() { 12.0 + 12.0 } else if i.shortcut.is_empty() { 0.0 } else { 16.0 + m.text_width(&i.shortcut, small) };
            m.text_width(&i.label, label) + right
        })
        .fold(0.0, f32::max);
    let w = (widest + if marks { g::MARK } else { 0.0 } + 2.0 * (g::PAD + g::GROUP_PAD + g::INSET)).clamp(g::MIN_W, g::MAX_W);
    let groups = groups(items);
    let rows: usize = groups.iter().map(|g| g.len()).sum();
    let h = 2.0 * g::PAD
        + groups.iter().map(|grp| 2.0 * g::GROUP_PAD + grp.len() as f32 * row + (grp.len() - 1) as f32 * g::ROW_GAP).sum::<f32>()
        + groups.len().saturating_sub(1) as f32 * g::GROUP_GAP;
    (w, if rows == 0 { 2.0 * g::PAD + 2.0 * g::GROUP_PAD + row } else { h })
}

/// The menu with its open submenus, over everything but dialogs. A click
/// beside it closes it.
pub(super) fn tray_menu(c: &mut Ctx, v: &TrayMenuView, m: &mut dyn Measure) {
    let (ow, oh) = c.input.output;
    c.hits.push(Hit { rect: RectF::new(0.0, 0.0, ow, oh), action: Action::CloseTrayMenu });
    let theme = c.input.theme;
    let z = c.input.zone;
    let inset = theme.shell.screen_inset;
    let (left, right) = (z.x + inset, z.x + z.w - inset);
    let top = z.y + theme.shell.top_bar_inset + theme.shell.top_bar_height + g::MARGIN;
    let bottom = z.y + z.h - g::MARGIN;
    let label = c.ts(14.0, 400, c.text_color());
    let small = c.ts(12.0, 400, c.text2());
    // Under its icon (or pin), its left edge a little left of the icon's.
    let at = v.pin.map_or(Action::Tray(v.item), Action::Pin);
    let anchor = c.hits.iter().find(|h| h.action == at).map(|h| h.rect);
    let mut parent: Option<(RectF, f32)> = None;
    for (depth, items) in v.menu.columns(v.open).into_iter().enumerate() {
        let (w, natural) = size(items, g::ROW, m, &label, &small);
        // A menu taller than the screen squeezes its lines rather than run off it.
        let rows = groups(items).iter().map(|g| g.len()).sum::<usize>().max(1) as f32;
        let row = if natural <= bottom - top { g::ROW } else { (g::ROW - (natural - (bottom - top)) / rows).max(g::MIN_ROW) };
        // Lines that still do not fit are left off its end.
        let h = size(items, row, m, &label, &small).1.min(bottom - top);
        let r = match parent {
            None => {
                let x = anchor.map_or(right - w, |a| a.x - g::PAD);
                RectF::new(x.clamp(left, (right - w).max(left)), top, w, h)
            }
            // Beside the line that opened it, or on the other side when there is no room.
            Some((col, line_y)) => {
                let x = if col.x + col.w + 4.0 + w <= right { col.x + col.w + 4.0 } else { (col.x - 4.0 - w).max(left) };
                let y = (line_y - g::PAD - g::GROUP_PAD).min(bottom - h).max(top.min(bottom - h));
                RectF::new(x, y, w, h)
            }
        };
        let opened = v.open.get(depth).copied();
        let line_y = column(c, depth, r, items, row, opened, m, &label, &small);
        match line_y {
            Some(y) => parent = Some((r, y)),
            None => break,
        }
    }
}

/// One column at `r`; the top of the line `opened`, where its submenu goes.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame being built, where, what it shows and the measure; each is used once
fn column(c: &mut Ctx, depth: usize, r: RectF, items: &[MenuItem], row: f32, opened: Option<i32>, m: &mut dyn Measure, label: &TextStyle, small: &TextStyle) -> Option<f32> {
    let theme = c.input.theme;
    // Without blur the veil alone hides what is under it.
    let glass = Frost::panel(theme.radius.row + g::PAD, c.pal(), &theme.glass, c.dark(), c.input.blur && !c.input.solid);
    c.prims.extend(glass.prims(&format!("tray-menu-{depth}"), r));
    c.hits.push(Hit { rect: r, action: Action::Noop });
    let marks = items.iter().any(|i| i.toggle != Toggle::None);
    let mut opened_y = None;
    let mut y = r.y + g::PAD;
    if items.iter().all(|i| i.separator) {
        // Filled when it is about to be shown, or empty for good.
        let st = TextStyle { color: c.text2(), ..*label };
        c.text((r.x + g::PAD + g::GROUP_PAD + g::INSET, y + g::GROUP_PAD + (row - 14.0 * 1.3) / 2.0), "Пусто", st);
        return None;
    }
    let limit = r.y + r.h - g::PAD;
    for (gi, group) in groups(items).into_iter().enumerate() {
        let fit = ((limit - y - 2.0 * g::GROUP_PAD + g::ROW_GAP) / (row + g::ROW_GAP)).floor().max(0.0) as usize;
        let group = &group[..group.len().min(fit)];
        if group.is_empty() {
            break;
        }
        let gh = 2.0 * g::GROUP_PAD + group.len() as f32 * row + (group.len() - 1) as f32 * g::ROW_GAP;
        let tile = RectF::new(r.x + g::PAD, y, r.w - 2.0 * g::PAD, gh);
        if gi > 0 {
            let rule = glass.rule(&format!("tray-menu-{depth}-rule-{gi}"), tile.x + g::INSET, y - g::GROUP_GAP / 2.0 - 1.0, tile.w - 2.0 * g::INSET);
            c.prims.extend(rule);
        }
        let mut ly = tile.y + g::GROUP_PAD;
        for item in group {
            let line = RectF::new(tile.x + g::GROUP_PAD, ly, tile.w - 2.0 * g::GROUP_PAD, row);
            let action = if item.enabled { Action::TrayMenuItem(item.id) } else { Action::Noop };
            if opened == Some(item.id) && item.opens() {
                opened_y = Some(ly);
            }
            // Lit glass under the pointer; an open submenu keeps its line lit.
            if item.enabled && (opened == Some(item.id) || c.hovered(line, &action)) {
                c.plate(format!("tray-menu-line-{}", item.id), line, glass.row(theme.radius.row));
            }
            self::line(c, line, item, marks, label, small, m);
            c.hits.push(Hit { rect: line, action });
            ly += row + g::ROW_GAP;
        }
        y += gh + g::GROUP_GAP;
    }
    opened_y
}

/// The words and marks of one line.
fn line(c: &mut Ctx, r: RectF, item: &MenuItem, marks: bool, label: &TextStyle, small: &TextStyle, m: &mut dyn Measure) {
    let mid = r.y + r.h / 2.0;
    let ink = if item.enabled { c.text_color() } else { c.text2().with_alpha(c.text2().a * 0.6) };
    let mut x = r.x + g::INSET;
    if marks {
        match item.toggle {
            Toggle::Check(true) => c.icon(RectF::new(x, mid - 8.0, 16.0, 16.0), Icon::Check, ink),
            Toggle::Radio(on) => {
                let ring = RectF::new(x + 2.0, mid - 6.0, 12.0, 12.0);
                c.plate(format!("tray-menu-radio-{}", item.id), ring, PlateStyle { ring: ink, ring_w: 1.25, ..PlateStyle::fill(6.0, Color::TRANSPARENT, Color::TRANSPARENT) });
                if on {
                    let dot = RectF::new(x + 5.0, mid - 3.0, 6.0, 6.0);
                    c.plate(format!("tray-menu-radio-{}-on", item.id), dot, PlateStyle::fill(3.0, ink, ink));
                }
            }
            _ => {}
        }
        x += g::MARK;
    }
    let mut right_w = 0.0;
    if item.opens() {
        c.icon(RectF::new(r.x + r.w - g::INSET - 12.0, mid - 6.0, 12.0, 12.0), Icon::ChevronRight, c.text2());
        right_w = 12.0 + 12.0;
    } else if !item.shortcut.is_empty() {
        let w = m.text_width(&item.shortcut, small);
        c.text((r.x + r.w - g::INSET - w, mid - 12.0 * 1.3 / 2.0), item.shortcut.clone(), *small);
        right_w = w + 16.0;
    }
    let st = TextStyle { color: ink, ..*label };
    let words = m.ellipsize(&item.label, r.x + r.w - g::INSET - right_w - x, &st);
    c.text((x, mid - 14.0 * 1.3 / 2.0), words, st);
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    fn item(id: i32, label: &str) -> MenuItem {
        MenuItem { id, label: label.into(), enabled: true, ..Default::default() }
    }

    fn menu() -> Menu {
        let sep = MenuItem { id: 2, separator: true, enabled: true, ..Default::default() };
        let more = MenuItem { submenu: true, children: vec![item(5, "Вложенный пункт"), MenuItem { toggle: Toggle::Radio(true), ..item(6, "Радио А") }], ..item(4, "Ещё") };
        Menu {
            revision: 1,
            items: vec![
                item(1, "Открыть"),
                sep.clone(),
                MenuItem { toggle: Toggle::Check(true), ..item(3, "Звук") },
                more,
                MenuItem { enabled: false, ..item(8, "Недоступно") },
                MenuItem { id: 9, ..sep },
                MenuItem { shortcut: "Ctrl+Q".into(), ..item(10, "Выход") },
            ],
        }
    }

    fn tray() -> Vec<TrayIcon> {
        vec![TrayIcon { id: 3, icon: None, name: "Nova Test".into() }]
    }

    #[test]
    fn the_menu_hangs_under_its_icon_in_groups() {
        let t = theme();
        let (tray, menu) = (tray(), menu());
        let s = build(&ShellInput { tray: &tray, tray_menu: Some(TrayMenuView { item: 3, pin: None, menu: &menu, open: &[] }), ..input(&t, &[]) }, &mut Mono);
        let panel = plate(&s, "tray-menu-0").expect("the menu");
        let icon = s.hits.iter().find(|h| h.action == Action::Tray(3)).unwrap().rect;
        assert!(panel.y > icon.y + icon.h && (panel.x - (icon.x - g::PAD)).abs() < 1.0, "under its icon: {panel:?} {icon:?}");
        assert!(plate(&s, "tray-menu-0-rule-1-line").is_some() && plate(&s, "tray-menu-0-rule-2-line").is_some(), "hairlines part the groups");
        assert!(plate(&s, "tray-menu-0-rule-3-line").is_none() && plate(&s, "tray-menu-0-rule-0-line").is_none(), "none above the first");
        let rule = plate(&s, "tray-menu-0-rule-1-line").unwrap();
        assert!(rule.x > panel.x && rule.x + rule.w < panel.x + panel.w && rule.h == 1.0, "inside the glass: {rule:?}");
        for words in ["Открыть", "Звук", "Ещё", "Недоступно", "Выход", "Ctrl+Q"] {
            assert!(texts(&s).contains(&words), "{words} is shown");
        }
        assert!(!texts(&s).contains(&"Вложенный пункт"), "the submenu is closed");
        let open = s.hits.iter().find(|h| h.action == Action::TrayMenuItem(1)).expect("a line takes clicks").rect;
        assert_eq!(s.hit_test(open.x + 5.0, open.y + 5.0), Some(&Action::TrayMenuItem(1)));
        assert!(!s.hits.iter().any(|h| h.action == Action::TrayMenuItem(8)), "a disabled line takes none");
        assert_eq!(s.hit_test(5.0, 900.0), Some(&Action::CloseTrayMenu), "a click beside it closes it");
        assert_eq!(s.hit_test(panel.x + 2.0, panel.y + 2.0), Some(&Action::Noop), "its edge swallows a click");
        assert!(s.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::Check, .. })) && s.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::ChevronRight, .. })));
    }

    #[test]
    fn a_submenu_opens_beside_its_line() {
        let t = theme();
        let (tray, menu) = (tray(), menu());
        let s = build(&ShellInput { tray: &tray, tray_menu: Some(TrayMenuView { item: 3, pin: None, menu: &menu, open: &[4] }), ..input(&t, &[]) }, &mut Mono);
        let (root, sub) = (plate(&s, "tray-menu-0").unwrap(), plate(&s, "tray-menu-1").expect("the submenu"));
        let line = s.hits.iter().find(|h| h.action == Action::TrayMenuItem(4)).unwrap().rect;
        assert!(sub.x >= root.x + root.w || sub.x + sub.w <= root.x, "beside the menu");
        assert!(sub.y <= line.y && sub.y + sub.h > line.y, "level with its line");
        assert!(plate(&s, "tray-menu-line-4").is_some(), "the line that opened it stays lit");
        assert!(texts(&s).contains(&"Вложенный пункт") && plate(&s, "tray-menu-radio-6-on").is_some());
        let hit = s.hits.iter().find(|h| h.action == Action::TrayMenuItem(5)).unwrap().rect;
        assert_eq!(s.hit_test(hit.x + 4.0, hit.y + 4.0), Some(&Action::TrayMenuItem(5)), "the submenu is over everything");
    }

    #[test]
    fn a_menu_near_the_right_edge_and_a_long_one_stay_on_screen() {
        let t = theme();
        let tray = tray();
        let long = Menu { revision: 1, items: (0..60).map(|i| item(i + 100, "Сеть Wi‑Fi")).collect() };
        let s = build(&ShellInput { tray: &tray, tray_menu: Some(TrayMenuView { item: 3, pin: None, menu: &long, open: &[] }), ..input(&t, &[]) }, &mut Mono);
        let panel = plate(&s, "tray-menu-0").unwrap();
        assert!(panel.x + panel.w <= 1920.0 && panel.y + panel.h <= 1080.0, "{panel:?}");
        let lines: Vec<RectF> = s.hits.iter().filter(|h| matches!(h.action, Action::TrayMenuItem(_))).map(|h| h.rect).collect();
        assert!(lines.iter().all(|r| r.h == g::MIN_ROW && r.y + r.h <= panel.y + panel.h), "the lines squeeze as far as they can");
        assert!(lines.len() > 20 && lines.len() < 60, "and what still does not fit is left off: {}", lines.len());
        let some = Menu { revision: 1, items: (0..28).map(|i| item(i + 100, "Сеть")).collect() };
        let s = build(&ShellInput { tray: &tray, tray_menu: Some(TrayMenuView { item: 3, pin: None, menu: &some, open: &[] }), ..input(&t, &[]) }, &mut Mono);
        let lines: Vec<RectF> = s.hits.iter().filter(|h| matches!(h.action, Action::TrayMenuItem(_))).map(|h| h.rect).collect();
        assert_eq!(lines.len(), 28, "squeezed, all of them fit");
        assert!(lines[0].h < g::ROW && lines[0].h > g::MIN_ROW);
        // An icon gone (or a menu for an agent): at the right, under the bar.
        let lost = build(&ShellInput { tray_menu: Some(TrayMenuView { item: 99, pin: None, menu: &menu(), open: &[] }), ..input(&t, &[]) }, &mut Mono);
        let panel = plate(&lost, "tray-menu-0").unwrap();
        assert_eq!(panel.x + panel.w, 1920.0 - t.shell.screen_inset);
    }

    #[test]
    fn hovered_lines_light_up() {
        let t = theme();
        let (tray, menu) = (tray(), menu());
        let open = Some(TrayMenuView { item: 3, pin: None, menu: &menu, open: &[] });
        let s = build(&ShellInput { tray: &tray, tray_menu: open, ..input(&t, &[]) }, &mut Mono);
        let hit = s.hits.iter().find(|h| h.action == Action::TrayMenuItem(10)).unwrap().clone();
        assert!(highlights(&hit.action));
        let lit = build(&ShellInput { tray: &tray, tray_menu: open, hover: Some(&hit), ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&lit, "tray-menu-line-10").is_some() && plate(&lit, "tray-menu-line-1").is_none());
    }
}
