// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Разрешение» and «Частота обновления» as pop-up buttons, as macOS has
//! them: the mode in a capsule, its menu with the colour each choice goes
//! out in; under each title, whether the size is the monitor's own and
//! how far full colour goes.

use super::*;

/// `3840×2160` as people read it: `3840 × 2160`.
fn size_label(s: &str) -> String {
    s.replace('×', " × ")
}

/// A choice and the colour it goes out in, when known.
fn with_color(label: String, color: Option<&String>) -> String {
    match color.filter(|c| !c.is_empty()) {
        Some(c) => format!("{label} · {c}"),
        None => label,
    }
}

/// Under «Разрешение»: the monitor's own size or which it is, and the
/// colour of the size it runs.
fn size_note(d: &DisplaysModel) -> String {
    let own = match d.size_native {
        Some(n) if n == d.size => "Родное для этого монитора".to_string(),
        Some(n) => d.sizes.get(n).map_or_else(String::new, |s| format!("Родное — {}", size_label(s))),
        None => String::new(),
    };
    let color = d.size_colors.get(d.size).filter(|c| !c.is_empty()).cloned().unwrap_or_default();
    [own, color].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// Under «Частота обновления»: why the mode it runs has less colour, else
/// how far up full colour goes at this size.
fn hz_note(d: &DisplaysModel) -> String {
    if !d.hz_note.is_empty() {
        return d.hz_note.clone();
    }
    let full = |i: usize| d.refresh_colors.get(i).is_some_and(|c| c == "полный цвет");
    let cut = |i: usize| d.refresh_colors.get(i).is_some_and(|c| c == "цвет 4:2:0");
    let any_cut = (0..d.refreshes.len()).any(cut);
    let top_full = (0..d.refreshes.len()).filter(|i| full(*i)).filter_map(|i| d.refreshes[i].parse::<u32>().ok()).max();
    match (top_full, any_cut) {
        (Some(hz), true) => format!("Полный цвет до {hz} Гц, выше — цвет 4:2:0"),
        (Some(_), false) => "Полный цвет на любой частоте".into(),
        (None, true) => "Цвет 4:2:0 на любой частоте".into(),
        (None, false) => String::new(),
    }
}

/// The two menus' choices: what the list says, what the button says.
fn choices(d: &DisplaysModel, menu: MonitorMenu) -> (Vec<String>, String) {
    match menu {
        MonitorMenu::Size => (
            d.sizes.iter().enumerate().map(|(i, s)| with_color(size_label(s), d.size_colors.get(i))).collect(),
            d.sizes.get(d.size).map(|s| size_label(s)).unwrap_or_default(),
        ),
        MonitorMenu::Refresh => (
            d.refreshes.iter().enumerate().map(|(i, r)| with_color(format!("{r} Гц"), d.refresh_colors.get(i))).collect(),
            d.refreshes.get(d.refresh).map(|r| format!("{r} Гц")).unwrap_or_default(),
        ),
    }
}

/// The two rows; returns where the open menu's button is.
pub(super) fn rows(c: &mut Ctx, g: &mut Group, d: &DisplaysModel, m: &mut dyn Measure) -> Option<RectF> {
    let mut open = None;
    let rows = [("set-mon-size", "Разрешение", size_note(d), MonitorMenu::Size), ("set-mon-hz", "Частота обновления", hz_note(d), MonitorMenu::Refresh)];
    for (id, title, note, menu) in rows {
        let (labels, label) = choices(d, menu);
        if labels.is_empty() {
            continue;
        }
        // As wide as the longest choice in the button, so it does not jump.
        let plain: Vec<String> = match menu {
            MonitorMenu::Size => d.sizes.iter().map(|s| size_label(s)).collect(),
            MonitorMenu::Refresh => d.refreshes.iter().map(|r| format!("{r} Гц")).collect(),
        };
        let w = picker::width(c, &plain, m);
        let placed = g.row(c, Row::new(id, title, &note, Trail::Space(w, pk::H)), m);
        let r = RectF::new(placed.control.x + placed.control.w - w, placed.control.y, w, pk::H);
        let shown = d.menu == Some(menu);
        picker::button(c, &format!("{id}-pick"), r, &label, shown, MonitorAction::Menu(menu).into(), m);
        if shown {
            open = Some(r);
        }
    }
    open
}

/// The open menu's list under its button at `anchor`: drawn last, over the page.
pub(super) fn menu(c: &mut Ctx, d: &DisplaysModel, anchor: RectF, m: &mut dyn Measure) {
    let Some(menu) = d.menu else { return };
    let (labels, _) = choices(d, menu);
    let (chosen, pick): (usize, &dyn Fn(usize) -> Action) = match menu {
        MonitorMenu::Size => (d.size, &|i| MonitorAction::Resolution(i).into()),
        MonitorMenu::Refresh => (d.refresh, &|i| MonitorAction::Refresh(i).into()),
    };
    picker::list(c, "set-mon-menu", anchor, (&labels, chosen), pick, MonitorAction::CloseMenu.into(), m);
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;

    #[test]
    fn the_size_and_the_refresh_are_menus_with_their_colours() {
        let mut d = g8(None, Some(false));
        d.refresh_colors = vec!["цвет 4:2:0".into(), "полный цвет".into(), "полный цвет".into()];
        d.size_colors = vec!["цвет 4:2:0".into()];
        let closed = scene_of(model(Some(d.clone())));
        assert!(has_text(&closed, "3840 × 2160") && has_text(&closed, "240 Гц"), "the buttons say what runs");
        assert!(!actions(&closed).iter().any(|a| matches!(a, Action::Settings(SettingsAction::Monitors(MonitorAction::Refresh(_))))), "closed: no choices");
        assert!(has_text(&closed, "Полный цвет до 120 Гц, выше — цвет 4:2:0"));
        assert!(has_text(&closed, "Родное для этого монитора · цвет 4:2:0"));
        d.menu = Some(MonitorMenu::Refresh);
        let open = scene_of(model(Some(d.clone())));
        let a = actions(&open);
        for i in 0..3 {
            assert!(a.contains(&MonitorAction::Refresh(i).into()), "{i}");
        }
        assert!(a.contains(&MonitorAction::CloseMenu.into()), "a click elsewhere closes it");
        assert!(has_text(&open, "240 Гц · цвет 4:2:0") && has_text(&open, "60 Гц · полный цвет"));
        d.menu = Some(MonitorMenu::Size);
        let a = actions(&scene_of(model(Some(d))));
        assert!(a.contains(&MonitorAction::Resolution(2).into()) && !a.contains(&MonitorAction::Refresh(0).into()));
    }

    #[test]
    fn a_size_not_the_monitors_own_names_the_one_that_is() {
        let mut d = g8(None, None);
        d.size = 1;
        assert_eq!(size_note(&d), "Родное — 3840 × 2160");
        d.size_native = None;
        assert_eq!(size_note(&d), "");
        d.hz_note = "4K 120 Гц по HDMI — цвет 4:2:0; полный цвет — через DisplayPort или 60 Гц".into();
        assert_eq!(hz_note(&d), d.hz_note, "the mode it runs is cut: that first");
    }

    #[test]
    fn the_menu_is_drawn_over_the_rest_of_the_page() {
        let mut d = g8(None, Some(true));
        d.menu = Some(MonitorMenu::Size);
        let s = scene_of(model(Some(d)));
        let list = s.prims.iter().position(|p| matches!(p, Prim::Plate { id, .. } if id == "set-mon-menu")).unwrap();
        let night = s.prims.iter().position(|p| matches!(p, Prim::Plate { id, .. } if id == "set-mon-light-group")).unwrap();
        assert!(list > night, "after the last group");
    }
}
