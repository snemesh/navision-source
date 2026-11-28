// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Tabs across a restart of NovaOS: the snapshot keeps for each tab whose
//! window it was a tab of (by the key of that window's first tab), its
//! place among the tabs and whether it was the one shown. Tabs come back
//! one by one, in any order; each that comes joins those of its window
//! that are back already, in their old order, the one shown before shown
//! again. Without Wayland: the desktop and commands for it.

use super::key::Key;
use nova_core::{Command, Desktop, WindowId};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// What a window was among the tabs of its window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tab {
    /// The key of its window's first tab: the same for all its tabs.
    pub of: Key,
    pub index: usize,
    #[serde(default)]
    pub shown: bool,
}

/// What window `id` is among its window's tabs, by the windows' `keys`;
/// none for a window without tabs, or whose first tab has no key.
pub fn tab_of(desktop: &Desktop, id: WindowId, keys: &HashMap<WindowId, Key>) -> Option<Tab> {
    let (ids, shown) = desktop.tabs(id)?;
    let of = keys.get(ids.first()?)?.clone();
    Some(Tab { of, index: ids.iter().position(|t| *t == id)?, shown: shown == id })
}

/// What puts window `id`, back as `tab`, among the tabs of its window that
/// are `back` already: joined to them, all in their old order, the one
/// shown before shown. Nothing while it is the first of them back.
pub fn rejoin(desktop: &Desktop, id: WindowId, tab: &Tab, back: &HashMap<WindowId, Tab>) -> Vec<Command> {
    let mut members: Vec<(usize, WindowId, bool)> = back.iter().filter(|(w, t)| **w != id && t.of == tab.of && desktop.window(**w).is_some()).map(|(w, t)| (t.index, *w, t.shown)).collect();
    let Some(&(_, into, _)) = members.iter().min_by_key(|(i, w, _)| (*i, w.0)) else { return Vec::new() };
    members.push((tab.index, id, tab.shown));
    members.sort_by_key(|(i, w, _)| (*i, w.0));
    let mut out = vec![Command::JoinTabs { id, into }];
    out.extend(members.iter().enumerate().map(|(rank, (_, w, _))| Command::MoveTab { id: *w, index: rank }));
    if let Some((_, shown, _)) = members.iter().find(|m| m.2) {
        out.push(Command::SelectTab(*shown));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_core::{LayoutConfig, Rect};

    fn desktop() -> Desktop {
        let screen = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        Desktop::new(LayoutConfig { work_area: Rect::new(12.0, 50.0, 1896.0, 934.0), screen, gap: 10.0, min_size: (320.0, 200.0) }, 3)
    }

    fn term(s: &str) -> Key {
        Key::Terminal { session: s.into() }
    }

    #[test]
    fn tabs_come_back_together_in_their_order_with_the_one_shown() {
        // The last run: tabs 1, 2, 3 of one window, 2 shown.
        let mut before = desktop();
        let ids: Vec<_> = (1..=3).map(|i| before.open("t", &format!("nova-term-{i}"), None).0).collect();
        before.apply(Command::JoinTabs { id: ids[1], into: ids[0] });
        before.apply(Command::JoinTabs { id: ids[2], into: ids[0] });
        before.apply(Command::SelectTab(ids[1]));
        let keys: HashMap<WindowId, Key> = ids.iter().enumerate().map(|(i, id)| (*id, term(&(i + 1).to_string()))).collect();
        let tabs: Vec<Tab> = ids.iter().map(|id| tab_of(&before, *id, &keys).unwrap()).collect();
        assert_eq!(tabs[1], Tab { of: term("1"), index: 1, shown: true });

        // This run: they come back 3, 1, 2.
        let mut after = desktop();
        let mut back = HashMap::new();
        let mut now = HashMap::new();
        for i in [2, 0, 1] {
            let (id, _) = after.open("t", &format!("nova-term-{}", i + 1), None);
            now.insert(i, id);
            for c in rejoin(&after, id, &tabs[i], &back) {
                after.apply(c);
            }
            back.insert(id, tabs[i].clone());
        }
        let (order, shown) = after.tabs(now[&0]).expect("one window of tabs");
        assert_eq!(order, [now[&0], now[&1], now[&2]]);
        assert_eq!(shown, now[&1]);
        assert_eq!(after.placements().len(), 1);
    }

    #[test]
    fn a_window_without_tabs_keeps_none() {
        let mut d = desktop();
        let (id, _) = d.open("t", "nova-term-1", None);
        assert_eq!(tab_of(&d, id, &HashMap::from([(id, term("1"))])), None);
        assert!(rejoin(&d, id, &Tab { of: term("9"), index: 0, shown: true }, &HashMap::new()).is_empty(), "the first back");
    }
}
