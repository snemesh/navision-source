// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Managing a program from «Программы»: the menu of its icon (hide or show
//! it, show the hidden ones, remove it), the card that asks before a
//! removal, and the strip that shows a removal under way.

use super::*;
use super::launcher::{AppsAction, LauncherApp, LauncherView, CELL_W, ICON};

const MENU_W: f32 = 232.0;
const PAD: f32 = 6.0;
const ROW: f32 = 36.0;
const CARD_W: f32 = 420.0;
const CARD_H: f32 = 148.0;
const BUTTON: f32 = 40.0;

/// One row of the menu: its icon, label and what it does (`None`: greyed out).
struct Row {
    icon: Icon,
    label: &'static str,
    action: Option<AppsAction>,
    danger: bool,
}

/// The menu's rows for program `i`.
fn rows(view: &LauncherView, i: usize) -> Vec<Row> {
    let app = &view.apps[i];
    let row = |icon, label, action: Option<AppsAction>| Row { icon, label, action, danger: false };
    vec![
        if app.hidden { row(Icon::Eye, "Показать", Some(AppsAction::Unhide(i))) } else { row(Icon::Close, "Скрыть", Some(AppsAction::Hide(i))) },
        if view.show_hidden {
            row(Icon::Eye, "Не показывать скрытые", Some(AppsAction::ShowHidden(false)))
        } else {
            row(Icon::Eye, "Показать скрытые", Some(AppsAction::ShowHidden(true)))
        },
        // Only a package's program can be removed, one at a time.
        Row { danger: true, ..row(Icon::Trash, "Удалить программу", (app.package.is_some() && view.removing.is_none()).then_some(AppsAction::AskRemove(i))) },
    ]
}

/// The menu of program `i`, under its icon in `cell` (over the cell when
/// the screen has no room below, beside the icon when it has none over it
/// either: a window of one row); never on the icon it is about, never off
/// the screen.
pub(super) fn menu(c: &mut Ctx, view: &LauncherView, i: usize, cell: RectF, m: &mut dyn Measure) {
    let theme = c.input.theme;
    let p = c.pal().clone();
    let rows = rows(view, i);
    let h = PAD * 2.0 + rows.len() as f32 * ROW + PAD;
    let (ow, oh) = c.input.output;
    let (x, y) = place(cell, h, (ow, oh));
    let r = RectF::new(x, y, MENU_W, h);
    c.frost_under("apps-menu", r, theme.radius.inner + 4.0);
    c.shadows("apps-menu-shadow", r, theme.radius.inner + 4.0, &window_drops(&p, true));
    let fill = c.frosted(if c.input.solid { p.solid_window } else { p.window });
    c.plate("apps-menu", r, PlateStyle { rim: p.rim, edge_in: p.rim_low, ..PlateStyle::fill(theme.radius.inner + 4.0, fill, fill) });
    c.hits.push(Hit { rect: r, action: Action::Noop });
    let danger = theme.accent.danger;
    let mut ry = r.y + PAD;
    for (n, row) in rows.into_iter().enumerate() {
        // The last row stands apart: it cannot be undone.
        if n == 2 {
            c.plate("apps-menu-rule", RectF::new(r.x + 12.0, ry + PAD / 2.0, r.w - 24.0, 1.0), PlateStyle::fill(0.0, p.hair, p.hair));
            ry += PAD;
        }
        let rect = RectF::new(r.x + PAD, ry, r.w - PAD * 2.0, ROW);
        let enabled = row.action.is_some();
        let action = row.action.map(Action::Apps).unwrap_or(Action::Noop);
        if enabled && c.input.hover.is_some_and(|h| h.rect == rect && h.action == action) {
            c.plate(format!("apps-menu-hover-{n}"), rect, c.chip(theme.radius.inner));
        }
        let ink = match (enabled, row.danger) {
            (false, _) => c.text2().with_alpha(0.5),
            (true, true) => danger,
            (true, false) => c.text_color(),
        };
        c.icon(RectF::new(rect.x + 10.0, rect.y + (ROW - 16.0) / 2.0, 16.0, 16.0), row.icon, ink);
        let st = c.ts(13.5, 500, ink);
        c.text((rect.x + 36.0, rect.y + (ROW - 13.5 * 1.3) / 2.0), m.ellipsize(row.label, rect.w - 44.0, &st), st);
        c.hits.push(Hit { rect, action });
        ry += ROW;
    }
}

/// Where the menu `h` high of the icon in `cell` goes on a screen `ow` × `oh`.
fn place(cell: RectF, h: f32, (ow, oh): (f32, f32)) -> (f32, f32) {
    let x = (cell.x + (CELL_W - MENU_W) / 2.0).clamp(8.0, (ow - 8.0 - MENU_W).max(8.0));
    let (below, over) = (cell.y + 8.0 + ICON + 6.0, cell.y - 6.0 - h);
    if below + h <= oh - 8.0 {
        return (x, below);
    }
    if over >= 8.0 {
        return (x, over);
    }
    // Neither under nor over: to the right of the icon, or to its left at the screen's right edge.
    let icon = cell.x + (CELL_W - ICON) / 2.0;
    let right = icon + ICON + 6.0;
    let x = if right + MENU_W <= ow - 8.0 { right } else { (icon - 6.0 - MENU_W).max(8.0) };
    (x, (cell.y + 8.0).min(oh - 8.0 - h).max(8.0))
}

/// The card that asks before `app` is removed, over the window `win`; a
/// click beside it says no.
pub(super) fn confirm(c: &mut Ctx, app: &LauncherApp, win: RectF, m: &mut dyn Measure) {
    let theme = c.input.theme;
    let p = c.pal().clone();
    c.plate("apps-confirm-scrim", win, PlateStyle::fill(theme.radius.outer, p.shadow.with_alpha(0.18), p.shadow.with_alpha(0.18)));
    c.hits.push(Hit { rect: win, action: Action::Apps(AppsAction::CancelRemove) });
    let w = CARD_W.min(win.w - 32.0);
    let g = RectF::new((win.x + (win.w - w) / 2.0).round(), (win.y + (win.h - CARD_H) / 2.0).round().max(win.y + 48.0), w, CARD_H);
    c.frost_under("apps-confirm", g, theme.radius.inner + 4.0);
    c.shadows("apps-confirm-shadow", g, theme.radius.inner + 4.0, &window_drops(&p, true));
    let fill = c.frosted(if c.input.solid { p.solid_window } else { p.window });
    c.plate("apps-confirm", g, PlateStyle { rim: p.rim, edge_in: p.rim_low, ..PlateStyle::fill(theme.radius.inner + 4.0, fill, fill) });
    c.hits.push(Hit { rect: g, action: Action::Noop });
    let colors = theme.accent.danger_soft;
    let ic = RectF::new(g.x + 16.0, g.y + 16.0, 42.0, 42.0);
    c.raised("apps-confirm-ic", ic, c.gradient(21.0, colors), &c.glow(theme.glow.button, colors[1]));
    c.icon(RectF::new(ic.x + 11.5, ic.y + 11.5, 19.0, 19.0), Icon::Trash, c.on_accent());
    let qx = ic.x + 42.0 + 12.0;
    let qmax = g.x + g.w - 16.0 - qx;
    let qs = c.ts(15.0, 600, c.text_color());
    c.text((qx, g.y + 16.0), m.ellipsize(&format!("Удалить «{}»?", app.name), qmax, &qs), qs);
    let ls = c.ts(12.0, 400, c.text2());
    let package = app.package.as_deref().unwrap_or("");
    for (n, line) in [format!("Удалится пакет {package}."), "NovaOS спросит пароль администратора.".to_string()].iter().enumerate() {
        c.text((qx, g.y + 16.0 + 22.0 + n as f32 * 16.0), m.ellipsize(line, qmax, &ls), ls);
    }
    let by = g.y + g.h - 16.0 - BUTTON;
    let buttons = [(Tint::Clear, "Отмена", Action::Apps(AppsAction::CancelRemove)), (Tint::Accent(colors[1]), "Удалить", Action::Apps(AppsAction::ConfirmRemove))];
    c.button_row("apps-confirm-btn", g.x + g.w - 16.0, by, Size::L, &buttons, m);
}

/// The strip at `r` that shows the removal of `name`: what is going on
/// and, when the package manager tells, how far along it is.
pub(super) fn progress(c: &mut Ctx, r: RectF, name: &str, percent: Option<u8>, m: &mut dyn Measure) {
    let st = c.ts(12.5, 500, c.text_color());
    let text = match percent {
        Some(p) => format!("Удаляется «{name}» — {p}%"),
        None => format!("Удаляется «{name}»…"),
    };
    c.text((r.x, r.y + 4.0), m.ellipsize(&text, r.w, &st), st);
    let track = RectF::new(r.x, r.y + 28.0, r.w, 6.0);
    let p = c.pal().clone();
    c.plate("apps-progress-track", track, PlateStyle::fill(3.0, p.hair, p.hair));
    // Without a percent the bar waits at a sliver: nothing moves while idle.
    let done = percent.map_or(0.04, |p| (f32::from(p) / 100.0).clamp(0.04, 1.0));
    let [a, b] = c.accent();
    c.plate("apps-progress-bar", RectF::new(track.x, track.y, (track.w * done).round(), track.h), PlateStyle::fill(3.0, a, b));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::testkit::{input, plate, texts, theme, Mono};

    fn app(name: &str, hidden: bool, package: Option<&str>) -> LauncherApp {
        LauncherApp { name: name.into(), icon: None, hidden, package: package.map(Into::into), ..Default::default() }
    }

    #[test]
    fn the_menu_offers_what_fits_the_program() {
        let apps = [app("Steam", false, Some("steam-installer (apt)")), app("XTerm", true, None)];
        let view = LauncherView { show_hidden: true, ..LauncherView::new(&apps) };
        let actions = |i| rows(&view, i).into_iter().map(|r| (r.label, r.action)).collect::<Vec<_>>();
        assert_eq!(
            actions(0),
            [("Скрыть", Some(AppsAction::Hide(0))), ("Не показывать скрытые", Some(AppsAction::ShowHidden(false))), ("Удалить программу", Some(AppsAction::AskRemove(0)))]
        );
        assert_eq!(actions(1)[0], ("Показать", Some(AppsAction::Unhide(1))));
        assert_eq!(actions(1)[2], ("Удалить программу", None), "no package: nothing to remove");
        let busy = LauncherView { removing: Some(("Gimp", Some(40))), ..view };
        assert_eq!(rows(&busy, 0)[2].action, None, "one removal at a time");
    }

    fn inside(outer: RectF, r: RectF) -> bool {
        r.x >= outer.x && r.y >= outer.y && r.x + r.w <= outer.x + outer.w && r.y + r.h <= outer.y + outer.h
    }

    #[test]
    fn hidden_programs_show_only_when_asked_and_the_menu_stays_in_the_window() {
        let t = theme();
        let apps: Vec<LauncherApp> = (0..12).map(|i| app(&format!("App {i}"), i == 3, Some("x (apt)"))).collect();
        let mut inp = input(&t, &[]);
        inp.apps = Some(LauncherView::new(&apps));
        let s = build(&inp, &mut Mono);
        assert!(!s.hits.iter().any(|h| h.action == Action::LaunchApp(3)), "hidden");
        assert!(s.hits.iter().any(|h| h.action == Action::LaunchApp(11)), "the others keep their index");
        for i in [0, 7, 11] {
            inp.apps = Some(LauncherView { show_hidden: true, menu: Some(i), ..LauncherView::new(&apps) });
            let s = build(&inp, &mut Mono);
            assert!(s.hits.iter().any(|h| h.action == Action::LaunchApp(3)), "shown when asked");
            let menu = plate(&s, "apps-menu").unwrap();
            assert!(inside(RectF::new(0.0, 0.0, 1920.0, 1080.0), menu), "menu of {i} on the screen: {menu:?}");
            let icon = s.hits.iter().find(|h| h.action == Action::LaunchApp(i)).unwrap().rect;
            assert!(menu.y >= icon.y + 8.0 + ICON, "the menu leaves the icon in sight: {menu:?} under {icon:?}");
            let win = plate(&s, "apps").unwrap();
            let remove = s.hits.iter().find(|h| h.action == Action::Apps(AppsAction::AskRemove(i))).expect("remove row").rect;
            assert_eq!(s.hit_test(remove.x + 5.0, remove.y + 5.0), Some(&Action::Apps(AppsAction::AskRemove(i))), "on top of the icons");
            assert_eq!(s.hit_test(win.x + 3.0, win.y + 3.0), Some(&Action::Apps(AppsAction::CloseMenu)));
        }
    }

    #[test]
    fn a_removal_is_asked_for_and_then_shown_under_way() {
        let t = theme();
        let apps = [app("Steam", false, Some("steam-installer (apt)"))];
        let mut inp = input(&t, &[]);
        inp.apps = Some(LauncherView { confirm: Some(0), ..LauncherView::new(&apps) });
        let s = build(&inp, &mut Mono);
        assert!(texts(&s).contains(&"Удалить «Steam»?"));
        assert!(texts(&s).contains(&"Удалится пакет steam-installer (apt)."));
        let yes = s.hits.iter().find(|h| h.action == Action::Apps(AppsAction::ConfirmRemove)).expect("yes").rect;
        assert_eq!(s.hit_test(yes.x + 4.0, yes.y + 4.0), Some(&Action::Apps(AppsAction::ConfirmRemove)));
        let win = plate(&s, "apps").unwrap();
        assert_eq!(s.hit_test(win.x + 3.0, win.y + 3.0), Some(&Action::Apps(AppsAction::CancelRemove)), "beside the card says no");
        assert!(!s.hits.iter().any(|h| h.action == Action::LaunchApp(0)) || s.hit_test(win.x + win.w / 2.0, win.y + 70.0) != Some(&Action::LaunchApp(0)));
        inp.apps = Some(LauncherView { removing: Some(("Steam", Some(45))), ..LauncherView::new(&apps) });
        let s = build(&inp, &mut Mono);
        assert!(texts(&s).contains(&"Удаляется «Steam» — 45%"));
        let (track, bar) = (plate(&s, "apps-progress-track").unwrap(), plate(&s, "apps-progress-bar").unwrap());
        assert!((bar.w / track.w - 0.45).abs() < 0.01);
        assert!(inside(plate(&s, "apps").unwrap(), track));
    }
}
