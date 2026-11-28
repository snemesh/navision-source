// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window menu under the top bar's app name (prototype `#appMenu`):
//! the window's app and title, then what can be done with it — maximize,
//! tile the desktop and pick its layout, send it to another desktop, pin
//! it to the top bar, ask Помощник about it, close it.

use super::top_bar::face;
use super::*;

/// Geometry of the prototype's `#appMenu` (padding 10, rows 44), 20 px wider
/// for Помощник's label beside its keycaps.
mod wm {
    pub const W: f32 = 360.0;
    pub const PAD: f32 = 10.0;
    pub const GAP: f32 = 8.0;
    pub const HEAD: f32 = 48.0;
    pub const APP: f32 = 42.0;
    pub const ROW: f32 = 44.0;
    pub const MIC: f32 = 30.0;
    /// The round buttons of «На стол» (`.mdesks button`).
    pub const DESK: f32 = 30.0;
    pub const DESK_GAP: f32 = 6.0;
    /// How faint a row is that has nothing to act on.
    pub const DISABLED: f32 = 0.45;
}

/// What the window menu shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowMenuView<'a> {
    /// The window it is about; none when the desktop has no window.
    pub window: Option<WindowId>,
    /// Keycaps of «Разложить окна» and of Помощник as Settings →
    /// Сочетания shows them, joined by spaces; empty when unbound.
    pub tile_keys: &'a str,
    pub ask_keys: &'a str,
    /// The shown desktop's layout ([`nova_core::layout::LAYOUTS`]) and
    /// whether its windows are tiled now.
    pub layout: &'a str,
    pub tiled: bool,
    /// The window is pinned to the top bar.
    pub pinned: bool,
}

/// An item of the window menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowMenuItem {
    /// Maximize the window, or give it its size back.
    Maximize,
    /// Tile the desktop, or float it again.
    Tile,
    /// Tile the desktop with a layout, by its index in
    /// [`nova_core::layout::LAYOUTS`].
    Layout(usize),
    /// Send the window to a desktop, by index, and go there with it.
    ToDesk(usize),
    /// Pin the window to the top bar, or take its pin away.
    Pin,
    /// Помощник opens with a question about the window typed in.
    Ask,
    Close,
}

/// The menu under the center pill.
pub(super) fn window_menu(c: &mut Ctx, v: &WindowMenuView, m: &mut dyn Measure) {
    let (ow, oh) = c.input.output;
    let theme = c.input.theme;
    let p = theme.palette(c.input.mode).clone();
    // A click outside closes the menu, the app's name in the bar too.
    c.hits.push(Hit { rect: RectF::new(0.0, 0.0, ow, oh), action: Action::CloseWindowMenu });

    let w = v.window.and_then(|id| c.input.windows.iter().find(|w| w.id == id));
    let group_h = |n: usize| 10.0 + n as f32 * wm::ROW + n.saturating_sub(1) as f32 * 2.0;
    let groups = [4, 2, 1, 1];
    let body: f32 = groups.iter().map(|&n| group_h(n)).sum::<f32>() + wm::GAP * (groups.len() - 1) as f32;
    let h = wm::PAD * 2.0 + wm::HEAD + wm::GAP + body;
    let inset = theme.shell.screen_inset;
    let z = c.input.zone;
    let width = wm::W.min(z.w - 2.0 * inset);
    let r = RectF::new(z.x + (z.w - width) / 2.0, z.y + theme.shell.top_bar_inset + theme.shell.top_bar_height + 8.0, width, h);
    c.frost_under("wmenu", r, theme.radius.outer);
    c.shadows("wmenu-shadow", r, theme.radius.outer, &window_drops(&p, true));
    let fill = c.frosted(if c.input.solid { p.solid_window } else { p.window });
    c.plate("wmenu", r, PlateStyle { rim: p.rim, edge_in: p.rim_low, ..PlateStyle::fill(theme.radius.outer, fill, fill) });
    c.hits.push(Hit { rect: r, action: Action::Noop });

    // Head (`.mhead`): the app's round face, its name, the window's title.
    let (hx, hy) = (r.x + wm::PAD + 6.0, r.y + wm::PAD + 4.0);
    let app = RectF::new(hx, hy, wm::APP, wm::APP);
    face(c, w).draw(c, "wmenu-app", app, wm::APP / 2.0, 19.0);
    let (name, sub) = head_texts(w, c.input.active_workspace);
    let tx = app.x + wm::APP + 12.0;
    let tmax = r.x + r.w - wm::PAD - 6.0 - tx;
    let ns = c.ts(15.0, 600, c.text_color());
    c.text((tx, hy + 3.0), m.ellipsize(&name, tmax, &ns), ns);
    let ss = c.ts(12.0, 400, c.text2());
    c.text((tx, hy + 3.0 + 20.0), m.ellipsize(&sub, tmax, &ss), ss);

    let inner = r.w - 2.0 * wm::PAD;
    let mut y = r.y + wm::PAD + wm::HEAD + wm::GAP;
    let some = w.is_some();
    let maximized = w.is_some_and(|w| w.maximized);
    let current = nova_core::layout::by_id(v.layout).map_or("", |l| l.title());
    let rows: [&[Row]; 4] = [
        &[
            Row { item: Some(WindowMenuItem::Maximize), icon: Icon::Max, label: if maximized { "Вернуть размер" } else { "Развернуть" }, keys: "2× клик", on: some, mic: Mic::Plain, tail: Tail::Keys },
            Row { item: Some(WindowMenuItem::Tile), icon: Icon::Columns, label: if v.tiled { "Не раскладывать окна" } else { "Разложить окна" }, keys: v.tile_keys, on: true, mic: Mic::Plain, tail: Tail::Keys },
            Row { item: None, icon: Icon::Grid, label: "На стол", keys: "", on: some, mic: Mic::Plain, tail: Tail::Desks },
            Row { item: Some(WindowMenuItem::Pin), icon: Icon::TopBar, label: if v.pinned { "Открепить от панели" } else { "Закрепить в панели" }, keys: "", on: some, mic: Mic::Plain, tail: Tail::Keys },
        ],
        &[
            Row { item: None, icon: Icon::Columns, label: "Раскладка", keys: current, on: true, mic: Mic::Plain, tail: Tail::Name },
            Row { item: None, icon: Icon::Columns, label: "", keys: "", on: true, mic: Mic::Plain, tail: Tail::Layouts },
        ],
        &[Row { item: Some(WindowMenuItem::Ask), icon: Icon::Spark, label: "Спросить Помощника", keys: v.ask_keys, on: true, mic: Mic::Violet, tail: Tail::Keys }],
        &[Row { item: Some(WindowMenuItem::Close), icon: Icon::Close, label: "Закрыть окно", keys: "", on: some, mic: Mic::Danger, tail: Tail::Keys }],
    ];
    for (gi, group) in rows.into_iter().enumerate() {
        let g = RectF::new(r.x + wm::PAD, y, inner, group_h(group.len()));
        c.raised(format!("wmenu-group-{gi}"), g, c.tile(theme.radius.inner + 4.0), &c.tile_drops());
        for (i, row) in group.iter().enumerate() {
            let rr = RectF::new(g.x + 5.0, g.y + 5.0 + i as f32 * (wm::ROW + 2.0), g.w - 10.0, wm::ROW);
            let from = c.prims.len();
            match row.tail {
                Tail::Layouts => super::layout_picker::layout_row(c, rr, v.layout),
                Tail::Desks => {
                    draw_row(c, &format!("wmenu-{gi}-{i}"), rr, row, m);
                    desks(c, rr, row.label, w.is_some(), m);
                }
                Tail::Keys | Tail::Name => draw_row(c, &format!("wmenu-{gi}-{i}"), rr, row, m),
            }
            if !row.on {
                c.fade_from(from, wm::DISABLED);
            }
        }
        y += g.h + wm::GAP;
    }
}

/// How a row's round icon is painted (`.mic`, `.mic.vio`, `.mic.red`).
#[derive(Clone, Copy, PartialEq)]
enum Mic {
    Plain,
    Violet,
    Danger,
}

/// What a row shows at its right end.
#[derive(Clone, Copy, PartialEq)]
enum Tail {
    /// Its keycaps, if any.
    Keys,
    /// «На стол»'s desks, which take the clicks.
    Desks,
    /// A name in the secondary ink (the desktop's layout).
    Name,
    /// The whole row is the pictures of the layouts.
    Layouts,
}

struct Row<'a> {
    /// What a click on it does; none for a row whose parts take clicks.
    item: Option<WindowMenuItem>,
    icon: Icon,
    label: &'a str,
    /// A keycap at its right end, when not empty.
    keys: &'a str,
    /// It has something to act on.
    on: bool,
    mic: Mic,
    tail: Tail,
}

fn draw_row(c: &mut Ctx, id: &str, r: RectF, row: &Row, m: &mut dyn Measure) {
    let theme = c.input.theme;
    let danger = theme.accent.danger;
    let action = row.item.map(Action::WindowMenu);
    if action.as_ref().is_some_and(|a| row.on && c.hovered(r, a)) {
        if row.mic == Mic::Danger {
            let soft = danger.with_alpha(0.1);
            c.plate(format!("{id}-hover"), r, PlateStyle::fill(theme.radius.row, soft, soft));
        } else {
            c.raised(format!("{id}-hover"), r, c.chip(theme.radius.row), &c.chip_drops());
        }
    }
    let mic = RectF::new(r.x + 8.0, r.y + (wm::ROW - wm::MIC) / 2.0, wm::MIC, wm::MIC);
    let (fg, text) = match row.mic {
        Mic::Violet => {
            let violet = c.violet();
            c.raised(format!("{id}-mic"), mic, c.gradient(wm::MIC / 2.0, violet), &c.glow(theme.glow.button, violet[1]));
            (c.on_accent(), c.text_color())
        }
        Mic::Danger => {
            c.plate(format!("{id}-mic"), mic, PlateStyle::fill(wm::MIC / 2.0, danger.with_alpha(0.12), danger.with_alpha(0.12)));
            (danger, danger)
        }
        Mic::Plain => {
            c.raised(format!("{id}-mic"), mic, c.chip(wm::MIC / 2.0), &c.chip_drops());
            (c.text_color(), c.text_color())
        }
    };
    c.icon(RectF::new(mic.x + 7.5, mic.y + 7.5, 15.0, 15.0), row.icon, fg);
    let st = c.ts(14.0, 400, text);
    let lx = mic.x + wm::MIC + 12.0;
    let keys_w = if row.keys.is_empty() { 0.0 } else { kbd_width(c, row.keys, m) };
    let lmax = r.x + r.w - 8.0 - keys_w - lx - if keys_w > 0.0 { 8.0 } else { 0.0 };
    c.text((lx, r.y + (wm::ROW - 14.0 * 1.3) / 2.0), m.ellipsize(row.label, lmax, &st), st);
    if row.tail == Tail::Name {
        let ns = c.ts(13.0, 400, c.text2());
        let nw = m.text_width(row.keys, &ns);
        c.text((r.x + r.w - 10.0 - nw, r.y + (wm::ROW - 13.0 * 1.3) / 2.0), row.keys.to_owned(), ns);
    } else if keys_w > 0.0 {
        let dim = c.text2();
        kbd_in(c, format!("{id}-kbd"), r.x + r.w - 8.0 - keys_w, r.y + (wm::ROW - Size::S.height()) / 2.0, row.keys, dim, m);
    }
    if let Some(action) = action.filter(|_| row.on) {
        c.hits.push(Hit { rect: r, action });
    }
}

/// «На стол»'s round buttons at the row's right end: the desktop shown is
/// lit in the accent, the others send the window there. When there are too
/// many for the room right of the row's `label`, they get smaller rather than
/// run out of the menu, where a click meant to close it would move the window.
fn desks(c: &mut Ctx, r: RectF, label: &str, window: bool, m: &mut dyn Measure) {
    let n = c.input.workspaces;
    let current = c.input.active_workspace;
    let label_end = r.x + 8.0 + wm::MIC + 12.0 + m.text_width(label, &c.ts(14.0, 400, c.text_color())) + 8.0;
    let (right, natural) = (r.x + r.w - 8.0, n as f32 * wm::DESK + n.saturating_sub(1) as f32 * wm::DESK_GAP);
    let k = if natural > 0.0 { ((right - label_end) / natural).clamp(0.0, 1.0) } else { 1.0 };
    let (size, gap) = (wm::DESK * k, wm::DESK_GAP * k);
    let mut x = right - natural * k;
    for i in 0..n {
        let b = RectF::new(x, r.y + (wm::ROW - size) / 2.0, size, size);
        let action = Action::WindowMenu(WindowMenuItem::ToDesk(i));
        let here = i == current;
        let ink = if here {
            let [top, bottom] = c.accent();
            c.raised(format!("wmenu-desk-{i}"), b, PlateStyle::fill(size / 2.0, top, bottom), &c.glow(c.input.theme.glow.pill, bottom));
            c.on_accent()
        } else if window && c.hovered(b, &action) {
            let ring = c.accent()[0];
            c.raised(format!("wmenu-desk-{i}"), b, PlateStyle { ring, ring_w: 2.0, ..c.chip(size / 2.0) }, &c.chip_drops());
            c.text_color()
        } else {
            c.raised(format!("wmenu-desk-{i}"), b, c.chip(size / 2.0), &c.chip_drops());
            c.text2()
        };
        let label = (i + 1).to_string();
        let st = c.ts(12.0, 600, ink);
        let lw = m.text_width(&label, &st);
        c.text((b.x + (size - lw) / 2.0, b.y + (size - 12.0 * 1.3) / 2.0), label, st);
        if window && !here {
            c.hits.push(Hit { rect: b, action });
        }
        x += size + gap;
    }
}

/// The head's two lines: the app's name and the window's title, or the
/// desktop's when it has no window.
fn head_texts(w: Option<&WinInfo>, workspace: usize) -> (String, String) {
    match w {
        Some(w) => {
            let name = app_name(&w.app_id);
            let name = if name.is_empty() { if w.title.is_empty() { w.app_id.clone() } else { w.title.clone() } } else { name };
            let sub = if w.title.is_empty() || w.title == name { w.app_id.clone() } else { w.title.clone() };
            (name, sub)
        }
        None => (format!("Рабочий стол {}", workspace + 1), "Нет активного окна".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    #[test]
    fn ten_desks_stay_inside_the_menu_right_of_the_label() {
        // Past the menu's left edge a desk took the click that should close
        // the menu, and moved the window instead.
        let t = theme();
        let ws = [win(1, true)];
        let mut inp = input(&t, &ws);
        inp.window_menu = Some(WindowMenuView { window: Some(WindowId(1)), tile_keys: "Alt T", ask_keys: "Alt Пробел", layout: "columns", tiled: false, pinned: false });
        for n in [3, 10, 16] {
            inp.workspaces = n;
            let s = build(&inp, &mut Mono);
            let row = plate(&s, "wmenu-group-0").unwrap();
            let label = s.prims.iter().find_map(|p| match p { Prim::Text { pos, text, .. } if text == "На стол" => Some(pos.0), _ => None }).unwrap();
            let desks: Vec<RectF> = (0..n).map(|i| plate(&s, &format!("wmenu-desk-{i}")).unwrap()).collect();
            assert!(desks.iter().all(|b| b.x > label && b.x + b.w <= row.x + row.w), "{n} desks: {desks:?} in {row:?}");
            assert!(desks.windows(2).all(|p| p[0].x + p[0].w <= p[1].x), "{n} desks do not overlap");
        }
        inp.workspaces = 3;
        assert_eq!(plate(&build(&inp, &mut Mono), "wmenu-desk-0").unwrap().w, wm::DESK, "a few desks keep their size");
    }

    fn picks(s: &Scene) -> Vec<WindowMenuItem> {
        s.hits.iter().filter_map(|h| match h.action { Action::WindowMenu(i) => Some(i), _ => None }).collect()
    }

    #[test]
    fn the_app_name_opens_the_menu_and_a_click_outside_closes_it() {
        let t = theme();
        let ws = [win(1, true)];
        let mut inp = input(&t, &ws);
        let closed = build(&inp, &mut Mono);
        let name = closed.hits.iter().find(|h| h.action == Action::OpenWindowMenu).expect("the app's name takes clicks").rect;
        assert!(picks(&closed).is_empty(), "closed by default");
        assert!(closed.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::ChevronDown, .. })));

        inp.window_menu = Some(WindowMenuView { window: Some(WindowId(1)), tile_keys: "Alt T", ask_keys: "Alt Пробел", layout: "columns", tiled: false, pinned: false });
        let s = build(&inp, &mut Mono);
        assert!(s.prims.iter().any(|p| matches!(p, Prim::Icon { icon: Icon::ChevronUp, .. })), "the chevron turns while it is open");
        let mut want = vec![WindowMenuItem::Maximize, WindowMenuItem::Tile, WindowMenuItem::ToDesk(1), WindowMenuItem::ToDesk(2), WindowMenuItem::Pin, WindowMenuItem::Ask, WindowMenuItem::Close];
        want.extend((0..nova_core::layout::LAYOUTS.len()).map(WindowMenuItem::Layout));
        let mut got = picks(&s);
        want.sort_by_key(|i| format!("{i:?}"));
        got.sort_by_key(|i| format!("{i:?}"));
        assert_eq!(got, want, "the desktop shown is not a place to send it");
        assert_eq!(s.hit_test(name.x + name.w / 2.0, name.y + name.h / 2.0), Some(&Action::CloseWindowMenu), "the name closes it again");
        assert_eq!(s.hit_test(5.0, 900.0), Some(&Action::CloseWindowMenu), "a click outside closes it");
        let menu = plate(&s, "wmenu").unwrap();
        assert!((menu.x + menu.w / 2.0 - 960.0).abs() < 1.0 && menu.y > name.y + name.h, "under the center pill");
        for h in s.hits.iter().filter(|h| matches!(h.action, Action::WindowMenu(_))) {
            assert!(h.rect.x >= menu.x && h.rect.x + h.rect.w <= menu.x + menu.w && h.rect.y + h.rect.h <= menu.y + menu.h, "{:?} inside", h.action);
        }
        let words = texts(&s);
        for w in ["Терминал", "foot", "Развернуть", "Разложить окна", "Раскладка", "Колонки", "На стол", "Закрепить в панели", "Спросить Помощника", "Закрыть окно", "Alt T", "2× клик"] {
            assert!(words.contains(&w), "{w} in {words:?}");
        }
    }

    #[test]
    fn without_a_window_only_the_desktop_is_left() {
        let t = theme();
        let mut inp = input(&t, &[]);
        inp.window_menu = Some(WindowMenuView { window: None, tile_keys: "", ask_keys: "", layout: "columns", tiled: false, pinned: false });
        let s = build(&inp, &mut Mono);
        let mut got = picks(&s);
        got.sort_by_key(|i| format!("{i:?}"));
        got.retain(|i| !matches!(i, WindowMenuItem::Layout(_)));
        assert_eq!(got, [WindowMenuItem::Ask, WindowMenuItem::Tile], "nothing to maximize, send or close; a layout can be chosen for windows to come");
        assert!(texts(&s).contains(&"Рабочий стол 1") && texts(&s).contains(&"Нет активного окна"));
    }

    #[test]
    fn the_desktops_layout_is_lit_and_named() {
        let t = theme();
        let ws = [win(1, true)];
        let mut inp = input(&t, &ws);
        inp.window_menu = Some(WindowMenuView { window: Some(WindowId(1)), tile_keys: "", ask_keys: "", layout: "grid", tiled: true, pinned: false });
        let s = build(&inp, &mut Mono);
        assert!(texts(&s).contains(&"Сетка") && texts(&s).contains(&"Не раскладывать окна"), "{:?}", texts(&s));
        let grid = nova_core::layout::LAYOUTS.iter().position(|l| l.id() == "grid").unwrap();
        let lit = plate(&s, &format!("wmenu-layout-{grid}")).unwrap();
        let plain = plate(&s, "wmenu-layout-0").unwrap();
        assert!((lit.y - plain.y).abs() < 0.5 && lit.x > plain.x, "one row, in the registry's order");
        assert!(plate(&s, &format!("wmenu-layout-{grid}-3")).is_some(), "its picture has four windows");
        let menu = plate(&s, "wmenu").unwrap();
        assert!(lit.x + lit.w <= menu.x + menu.w && lit.y + lit.h <= menu.y + menu.h);
    }

    #[test]
    fn a_maximized_window_gets_its_size_back() {
        let t = theme();
        let mut w = win(1, true);
        w.maximized = true;
        let ws = [w];
        let mut inp = input(&t, &ws);
        inp.window_menu = Some(WindowMenuView { window: Some(WindowId(1)), tile_keys: "", ask_keys: "", layout: "columns", tiled: false, pinned: false });
        assert!(texts(&build(&inp, &mut Mono)).contains(&"Вернуть размер"));
    }

    #[test]
    fn hovered_rows_light_up() {
        let t = theme();
        let ws = [win(1, true)];
        let mut inp = input(&t, &ws);
        inp.window_menu = Some(WindowMenuView { window: Some(WindowId(1)), tile_keys: "", ask_keys: "", layout: "columns", tiled: false, pinned: false });
        let s = build(&inp, &mut Mono);
        let close = s.hits.iter().find(|h| h.action == Action::WindowMenu(WindowMenuItem::Close)).unwrap().clone();
        assert!(plate(&s, "wmenu-3-0-hover").is_none());
        inp.hover = Some(&close);
        assert!(plate(&build(&inp, &mut Mono), "wmenu-3-0-hover").is_some());
    }
}
