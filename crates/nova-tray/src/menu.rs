// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A tray icon's menu as NovaOS draws it: the program's dbusmenu layout,
//! with what is hidden left out and mnemonics taken off the labels.

use serde::{Deserialize, Serialize};

/// A checkmark or a radio button before the label, on or off.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "on", rename_all = "snake_case")]
pub enum Toggle {
    #[default]
    None,
    Check(bool),
    Radio(bool),
}

/// One line of a menu.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuItem {
    /// The program's id of it, what a click is reported with.
    pub id: i32,
    #[serde(default)]
    pub label: String,
    /// A line between groups; nothing else of it counts.
    #[serde(default, skip_serializing_if = "is_false")]
    pub separator: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "is_none")]
    pub toggle: Toggle,
    /// The keys it has in the program, as words («Ctrl+Q»); empty when none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub shortcut: String,
    /// It opens a submenu (`children-display: submenu`), maybe still empty
    /// until it is about to be shown.
    #[serde(default, skip_serializing_if = "is_false")]
    pub submenu: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<MenuItem>,
}

fn yes() -> bool {
    true
}
fn is_true(b: &bool) -> bool {
    *b
}
fn is_false(b: &bool) -> bool {
    !*b
}
fn is_none(t: &Toggle) -> bool {
    *t == Toggle::None
}

impl MenuItem {
    /// It opens a submenu rather than doing something.
    pub fn opens(&self) -> bool {
        self.submenu || !self.children.is_empty()
    }

    /// A line that takes a click: not a separator, enabled.
    pub fn clickable(&self) -> bool {
        !self.separator && self.enabled
    }
}

/// The whole menu: the lines of its root.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Menu {
    /// The layout's revision: a newer one replaces it.
    #[serde(default)]
    pub revision: u32,
    #[serde(default)]
    pub items: Vec<MenuItem>,
}

impl Menu {
    /// The line `id`, anywhere in the menu.
    pub fn find(&self, id: i32) -> Option<&MenuItem> {
        fn walk(items: &[MenuItem], id: i32) -> Option<&MenuItem> {
            items.iter().find_map(|i| if i.id == id { Some(i) } else { walk(&i.children, id) })
        }
        walk(&self.items, id)
    }

    /// The lines shown with the submenus of `open` opened, one column per
    /// level: the root, then each submenu. A path that no longer fits the
    /// menu ends where it stops fitting.
    pub fn columns(&self, open: &[i32]) -> Vec<&[MenuItem]> {
        let mut columns = vec![self.items.as_slice()];
        for id in open {
            let Some(item) = columns.last().and_then(|c| c.iter().find(|i| i.id == *id && i.opens())) else { break };
            columns.push(&item.children);
        }
        columns
    }

    /// How many of `open` still lead somewhere in this menu.
    pub fn open_depth(&self, open: &[i32]) -> usize {
        self.columns(open).len() - 1
    }

    /// Every line, depth first: what an agent reads.
    pub fn flatten(&self) -> Vec<(usize, &MenuItem)> {
        fn walk<'a>(items: &'a [MenuItem], depth: usize, out: &mut Vec<(usize, &'a MenuItem)>) {
            for i in items {
                out.push((depth, i));
                walk(&i.children, depth + 1, out);
            }
        }
        let mut out = Vec::new();
        walk(&self.items, 0, &mut out);
        out
    }
}

/// A dbusmenu label without its mnemonic: `_Open` is «Open», `__` an underscore.
pub fn strip_mnemonic(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if chars.peek() == Some(&'_') {
                chars.next();
                out.push('_');
            }
            continue;
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i32, label: &str) -> MenuItem {
        MenuItem { id, label: label.into(), enabled: true, ..Default::default() }
    }

    fn sample() -> Menu {
        let mut more = item(4, "Ещё");
        more.submenu = true;
        let mut deeper = item(5, "Глубже");
        deeper.children = vec![item(6, "Дно")];
        more.children = vec![deeper, item(7, "Рядом")];
        Menu { revision: 3, items: vec![item(1, "Открыть"), MenuItem { id: 2, separator: true, enabled: true, ..Default::default() }, more, item(8, "Выход")] }
    }

    #[test]
    fn mnemonics_come_off() {
        assert_eq!(strip_mnemonic("_Открыть"), "Открыть");
        assert_eq!(strip_mnemonic("Save __as_ file"), "Save _as file");
        assert_eq!(strip_mnemonic("plain"), "plain");
    }

    #[test]
    fn columns_follow_the_open_submenus() {
        let menu = sample();
        assert_eq!(menu.columns(&[]).len(), 1);
        let cols = menu.columns(&[4, 5]);
        assert_eq!(cols.len(), 3);
        assert_eq!(cols[2][0].label, "Дно");
        assert_eq!(menu.open_depth(&[4, 99, 5]), 1, "a submenu gone from the layout closes what was under it");
        assert_eq!(menu.open_depth(&[1]), 0, "a plain line opens nothing");
        assert_eq!(menu.find(6).map(|i| i.label.as_str()), Some("Дно"));
        assert_eq!(menu.flatten().iter().map(|(d, i)| (*d, i.id)).collect::<Vec<_>>(), [(0, 1), (0, 2), (0, 4), (1, 5), (2, 6), (1, 7), (0, 8)]);
    }

    #[test]
    fn what_a_line_takes() {
        let menu = sample();
        assert!(menu.find(4).unwrap().opens() && menu.find(5).unwrap().opens());
        assert!(!menu.find(2).unwrap().clickable(), "a separator takes no click");
        assert!(!MenuItem { enabled: false, ..item(9, "x") }.clickable());
    }

    #[test]
    fn lines_are_short_on_the_wire() {
        let line = serde_json::to_string(&item(1, "Открыть")).unwrap();
        assert_eq!(line, r#"{"id":1,"label":"Открыть"}"#);
        let check = MenuItem { toggle: Toggle::Check(true), enabled: false, ..item(3, "Звук") };
        let json = serde_json::to_string(&check).unwrap();
        assert_eq!(json, r#"{"id":3,"label":"Звук","enabled":false,"toggle":{"kind":"check","on":true}}"#);
        assert_eq!(serde_json::from_str::<MenuItem>(&json).unwrap(), check);
        let menu = sample();
        assert_eq!(serde_json::from_str::<Menu>(&serde_json::to_string(&menu).unwrap()).unwrap(), menu);
    }
}
