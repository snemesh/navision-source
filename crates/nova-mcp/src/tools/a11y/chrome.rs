// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shell's own chrome — top bar, dock, control centre, Settings, menus,
//! the window frames' controls — as the accessible app «NovaOS», from the
//! compositor's shell hits with their roles and labels. The shell draws
//! itself, so it has no AT-SPI tree; the same lines as `ui_tree` give it
//! one, in desktop pixels, ready for `click`.

use super::{
    element::{Element, Rect, States},
    find::Query,
    look::line,
    place::Place,
    walk::{Ids, Kept},
};
use nova_ipc::ShellHit;

const HEAD: &str = "The shell's chrome «NovaOS» (top bar, dock, open panels, window controls), from the compositor. Press a place with ui_act and its #id (it tells what changed); often a tool does it directly (set_system, set_look, change_setting, open_settings — how_to finds which). Bounds are logical desktop pixels x,y w×h.";

/// The places a person presses, in drawing order (bars, then the panels
/// over them), as elements; `action` is the shell's own word for each.
pub(super) fn elements(hits: &[ShellHit]) -> Vec<Kept> {
    let mut ids = Ids::default();
    hits.iter()
        .rev()
        .filter(|h| !h.role.is_empty())
        .map(|h| Kept {
            // One action can have two places (Помощник in the bar and the dock).
            id: ids.take(&(&h.action, h.x as i64, h.y as i64)),
            level: 0,
            element: Element { role: h.role.clone(), name: h.label.clone(), description: h.action.clone(), states: states(h), value: None, bounds: Some(Rect::new(h.x, h.y, h.w, h.h)), children: Vec::new() },
            hidden: 0,
        })
        .collect()
}

/// A switch that is on says so, as an app's does over AT-SPI: a toggle
/// button \[pressed\], anything else \[checked\]. No states at all reads as
/// enabled; a switch that is on says that too.
fn states(h: &ShellHit) -> States {
    let on = if h.role == "toggle button" { States::PRESSED } else { States::CHECKED };
    match h.checked {
        Some(true) => States((1 << on) | (1 << States::ENABLED) | (1 << States::SENSITIVE)),
        _ => States::default(),
    }
}

/// Desktop pixels stay what they are.
pub(super) fn desktop() -> Place {
    let all = Rect::new(-1e6, -1e6, 2e6, 2e6);
    Place::new(all, None, Some(all))
}

/// `ui_tree` without a window: every place of the chrome.
pub fn tree(hits: &[ShellHit], max: usize) -> String {
    let all = elements(hits);
    let mut out = format!("{HEAD}\n");
    if all.is_empty() {
        out.push_str("Nothing of the chrome takes a press now (a compositor older than this nova-mcp gives no roles).\n");
    }
    let place = desktop();
    for k in all.iter().take(max) {
        out.push_str("  ");
        out.push_str(&line(k, &place, false));
        out.push('\n');
    }
    if all.len() > max {
        out.push_str(&format!("Truncated: stopped at {max} elements (max_nodes): raise it, or ui_find for something specific.\n"));
    }
    out
}

/// `ui_find` without a window: the places of the chrome that match.
pub fn find(hits: &[ShellHit], query: &Query) -> String {
    let all = elements(hits);
    let mut found: Vec<(u32, &Kept)> = all.iter().filter_map(|k| query.score(&k.element).map(|s| (s, k))).collect();
    found.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
    let mut out = format!("{HEAD}\n");
    if found.is_empty() {
        out.push_str("Nothing of the chrome matches. Try other words, ui_tree without window_id to see it all, or a window's id for what is inside it.\n");
    } else {
        out.push_str(&format!("{} match{}, best first:\n", found.len(), if found.len() == 1 { "" } else { "es" }));
    }
    let place = desktop();
    for (_, k) in found.iter().take(25) {
        out.push_str(&line(k, &place, true));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(x: f64, y: f64, action: &str, role: &str, label: &str) -> ShellHit {
        ShellHit { x, y, w: 40.0, h: 30.0, action: action.into(), role: role.into(), label: label.into(), checked: None }
    }

    fn hits() -> Vec<ShellHit> {
        // Topmost first, as the compositor gives them.
        vec![hit(900.0, 400.0, "Settings(Section(9))", "page tab", "Bluetooth"), hit(10.0, 1040.0, "OpenFiles", "button", "Файлы"), hit(1850.0, 4.0, "OpenPower", "button", "Выключение"), hit(0.0, 0.0, "Resize(WindowId(1), Top)", "", "")]
    }

    #[test]
    fn the_chrome_reads_like_a_tree() {
        let t = tree(&hits(), 300);
        let lines: Vec<&str> = t.lines().skip(1).collect();
        assert_eq!(lines.len(), 3, "the resize band is no control: {t}");
        assert!(lines[0].contains("button \"Выключение\" (OpenPower) · 1850,4 40×30"), "{t}");
        assert!(lines[2].contains("page tab \"Bluetooth\""), "panels come last: {t}");
        assert!(tree(&hits(), 1).contains("Truncated"));
    }

    #[test]
    fn a_switch_that_is_on_says_so() {
        let on = ShellHit { checked: Some(true), ..hit(10.0, 10.0, "System(Wifi(false))", "toggle button", "Wi‑Fi") };
        let off = ShellHit { checked: Some(false), ..hit(10.0, 50.0, "System(Bluetooth(true))", "toggle button", "Bluetooth") };
        let t = tree(&[on, off], 10);
        assert!(t.contains("toggle button \"Wi‑Fi\" (System(Wifi(false))) [pressed]"), "as an app's switch reads: {t}");
        assert!(t.contains("toggle button \"Bluetooth\" (") && !t.contains("[pressed] · 10,50"), "{t}");
    }

    #[test]
    fn find_gives_the_centre_to_click() {
        let f = find(&hits(), &Query::new(Some("файлы"), None).unwrap());
        assert!(f.contains("1 match,"), "{f}");
        assert!(f.contains("button \"Файлы\" (OpenFiles) · 10,1040 40×30 · centre 30,1055"), "{f}");
        let f = find(&hits(), &Query::new(None, Some("page tab")).unwrap());
        assert!(f.contains("Bluetooth") && !f.contains("Файлы"), "{f}");
        assert!(find(&hits(), &Query::new(Some("кофе"), None).unwrap()).contains("Nothing of the chrome matches"));
    }
}
