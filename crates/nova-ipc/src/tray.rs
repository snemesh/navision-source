// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The tray as agents see and use it: the programs in it ([`TrayInfo`])
//! and what can be done to one ([`TrayAct`]) — the same clicks and menu
//! lines the user has.

use crate::Frame;
use serde::{Deserialize, Serialize};

/// An icon's menu and its lines, as `nova-trayd` reads them.
pub use nova_tray::{Menu as TrayMenu, MenuItem as TrayMenuItem, Status as TrayStatus, Toggle as TrayToggle};

/// One program in the tray.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrayInfo {
    /// What [`crate::Request::TrayAction`] names it by.
    pub id: u64,
    /// The program's own id («TelegramDesktop», «nm-applet»).
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub tooltip: String,
    #[serde(default)]
    pub status: TrayStatus,
    /// It has a menu NovaOS draws ([`TrayAct::Menu`]).
    #[serde(default)]
    pub menu: bool,
    /// Where its icon is in the top bar of the active output, logical
    /// pixels of the desktop; `None` when not shown (passive, or the
    /// minimal bar).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<Frame>,
}

/// What [`crate::Request::TrayAction`] does to an icon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum TrayAct {
    /// A left click: the program shows its window, as a rule.
    Activate,
    /// A middle click.
    SecondaryActivate,
    /// The program's own menu, for icons without one NovaOS draws.
    ContextMenu,
    /// The wheel over it, in steps (down or right positive).
    Scroll {
        delta: i32,
        #[serde(default)]
        horizontal: bool,
    },
    /// Open its menu on screen, as a right click → [`crate::Message::TrayMenu`]
    /// once the program has given it.
    Menu,
    /// Click line `item` of its menu (opening it first is not needed); a
    /// line with a submenu opens that submenu.
    Pick { item: i32 },
    /// Close its menu.
    CloseMenu,
}

/// The icon `key` names: its id, else words of its program id, title or
/// tooltip (any case). An error says what there is.
pub fn find_tray<'a>(items: &'a [TrayInfo], key: &str) -> Result<&'a TrayInfo, String> {
    if let Some(item) = key.parse::<u64>().ok().and_then(|id| items.iter().find(|i| i.id == id)) {
        return Ok(item);
    }
    let words = key.to_lowercase();
    let found: Vec<&TrayInfo> = items.iter().filter(|i| [&i.app, &i.title, &i.tooltip].iter().any(|s| s.to_lowercase().contains(&words))).collect();
    match found.as_slice() {
        [one] => Ok(one),
        [] if items.is_empty() => Err("the tray is empty".into()),
        [] => Err(format!("no tray icon «{key}»; there are: {}", list(items.iter()))),
        many => Err(format!("«{key}» names several tray icons: {}", list(many.iter().copied()))),
    }
}

fn list<'a>(items: impl Iterator<Item = &'a TrayInfo>) -> String {
    items.map(|i| format!("{} {}", i.id, if i.title.is_empty() { &i.app } else { &i.title })).collect::<Vec<_>>().join(", ")
}

/// The line of `menu` that `key` names: its id, else words of its label
/// (any case; a line that takes clicks over one that does not).
pub fn find_line(menu: &TrayMenu, key: &str) -> Result<i32, String> {
    let lines = menu.flatten();
    if let Some((_, line)) = key.parse::<i32>().ok().and_then(|id| lines.iter().find(|(_, l)| l.id == id && !l.separator)) {
        return Ok(line.id);
    }
    let words = key.to_lowercase();
    let mut found: Vec<&TrayMenuItem> = lines.iter().map(|(_, l)| *l).filter(|l| !l.separator && l.label.to_lowercase().contains(&words)).collect();
    if found.iter().any(|l| l.enabled) {
        found.retain(|l| l.enabled);
    }
    match found.as_slice() {
        [one] => Ok(one.id),
        [] => Err(format!("no line «{key}» in the menu")),
        // The exact label wins over lines that only contain it.
        many => many.iter().find(|l| l.label.to_lowercase() == words).map(|l| l.id).ok_or_else(|| format!("«{key}» names several lines: {}", many.iter().map(|l| format!("{} {}", l.id, l.label)).collect::<Vec<_>>().join(", "))),
    }
}

/// The menu as an agent reads it: a line each, indented by depth, with
/// its id, marks and what it does.
pub fn describe_menu(menu: &TrayMenu) -> String {
    let mut out = String::new();
    for (depth, line) in menu.flatten() {
        let pad = "  ".repeat(depth);
        if line.separator {
            out.push_str(&format!("{pad}——\n"));
            continue;
        }
        let mark = match line.toggle {
            TrayToggle::Check(on) => if on { "[x] " } else { "[ ] " },
            TrayToggle::Radio(on) => if on { "(•) " } else { "( ) " },
            TrayToggle::None => "",
        };
        let mut notes = Vec::new();
        if !line.enabled {
            notes.push("disabled".to_string());
        }
        if line.opens() {
            notes.push("submenu".to_string());
        }
        if !line.shortcut.is_empty() {
            notes.push(line.shortcut.clone());
        }
        let notes = if notes.is_empty() { String::new() } else { format!("  ({})", notes.join(", ")) };
        out.push_str(&format!("{pad}{:>4}  {mark}{}{notes}\n", line.id, line.label));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acts_are_spelled_for_scripts() {
        assert_eq!(serde_json::to_string(&TrayAct::Pick { item: 3 }).unwrap(), r#"{"do":"pick","item":3}"#);
        assert_eq!(serde_json::from_str::<TrayAct>(r#"{"do":"scroll","delta":-2}"#).unwrap(), TrayAct::Scroll { delta: -2, horizontal: false });
        assert_eq!(serde_json::from_str::<TrayAct>(r#"{"do":"activate"}"#).unwrap(), TrayAct::Activate);
        let info = TrayInfo { id: 1, app: "nm-applet".into(), title: String::new(), tooltip: String::new(), status: TrayStatus::NeedsAttention, menu: true, frame: None };
        let json = serde_json::to_string(&info).unwrap();
        assert!(json.contains(r#""status":"needs_attention""#) && !json.contains("frame"), "{json}");
        assert_eq!(serde_json::from_str::<TrayInfo>(&json).unwrap(), info);
    }

    fn info(id: u64, app: &str, title: &str) -> TrayInfo {
        TrayInfo { id, app: app.into(), title: title.into(), tooltip: String::new(), status: TrayStatus::Active, menu: true, frame: None }
    }

    #[test]
    fn icons_are_found_by_id_or_words() {
        let items = [info(3, "TelegramDesktop", "Telegram"), info(5, "nm-applet", "Network"), info(8, "steam", "Steam")];
        assert_eq!(find_tray(&items, "5").unwrap().app, "nm-applet");
        assert_eq!(find_tray(&items, "telegram").unwrap().id, 3);
        assert_eq!(find_tray(&items, "NETWORK").unwrap().id, 5);
        assert!(find_tray(&items, "zoom").unwrap_err().contains("3 Telegram"), "the error lists what there is");
        assert!(find_tray(&items[..2], "e").unwrap_err().contains("several"));
        assert_eq!(find_tray(&[], "x").unwrap_err(), "the tray is empty");
    }

    #[test]
    fn lines_are_found_by_id_or_label() {
        let line = |id, label: &str| TrayMenuItem { id, label: label.into(), enabled: true, ..Default::default() };
        let menu = TrayMenu {
            revision: 1,
            items: vec![
                line(1, "Открыть"),
                TrayMenuItem { separator: true, ..line(2, "") },
                TrayMenuItem { submenu: true, children: vec![line(5, "Открыть всё")], ..line(4, "Ещё") },
                TrayMenuItem { enabled: false, ..line(8, "Выход из аккаунта") },
                TrayMenuItem { toggle: TrayToggle::Check(true), shortcut: "Ctrl+Q".into(), ..line(10, "Выход") },
            ],
        };
        assert_eq!(find_line(&menu, "4"), Ok(4));
        assert_eq!(find_line(&menu, "открыть"), Ok(1), "the exact label over the one containing it");
        assert_eq!(find_line(&menu, "выход"), Ok(10), "an enabled line over a disabled one");
        assert_eq!(find_line(&menu, "всё"), Ok(5), "submenus are searched too");
        assert!(find_line(&menu, "2").is_err(), "a separator is no line");
        let text = describe_menu(&menu);
        assert!(text.contains("   4  Ещё  (submenu)\n     5  Открыть всё"), "{text}");
        assert!(text.contains("[x] Выход  (Ctrl+Q)") && text.contains("(disabled)") && text.contains("——"), "{text}");
    }
}
