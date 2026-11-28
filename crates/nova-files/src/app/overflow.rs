// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The toolbar's «»» menu: what a narrow window put away from its toolbar
//! (the views, sorting, the action menu, Nova, the search), offered as
//! menu rows in the toolbar's order, without submenus, as Finder's and every NSToolbar's
//! overflow menu has them. The window decides what did not fit; this
//! module only knows what was tucked and what each row does.

use super::{menu::Menu, FilesApp, MenuItem, MenuOn, Sub};

/// Which of the toolbar's controls the window tucked into «»».
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tucked {
    pub views: bool,
    pub sort: bool,
    /// The «⋯» action menu.
    pub actions: bool,
    /// «Спросить Nova о папке».
    pub ask: bool,
    pub search: bool,
}

impl Tucked {
    /// Whether anything was tucked: only then is there a «»».
    pub fn any(self) -> bool {
        self.views || self.sort || self.actions || self.ask || self.search
    }
}

impl FilesApp {
    /// The toolbar's «»» at `at`: rows for what `tucked` holds.
    pub fn open_overflow_menu(&mut self, at: (f32, f32), tucked: Tucked) {
        self.close_overlays();
        self.menu = Some(Menu { at, on: MenuOn::Overflow(tucked), sub: None, hot: None });
    }

    /// The «»» menu's groups, in the toolbar's order from the left.
    pub(super) fn overflow_groups(&self, t: Tucked) -> Vec<Vec<MenuItem>> {
        let mut groups = Vec::new();
        if t.views {
            groups.push(self.views().iter().map(|&v| MenuItem::View(v)).collect());
        }
        // The orders inline, not in a submenu: in a window this narrow a
        // submenu has no room beside the menu and would lie over its rows,
        // catching the pointer on its way down to them.
        if t.sort {
            groups.push(self.sub_items(Sub::Sort));
            groups.push(vec![MenuItem::Hidden]);
        }
        let mut rest = Vec::new();
        if t.actions {
            rest.push(MenuItem::Actions);
        }
        if t.ask {
            rest.push(MenuItem::AskFolder);
        }
        if t.search {
            rest.push(MenuItem::Search);
        }
        groups.push(rest);
        groups
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{home, opened};
    use crate::View;
    use std::fs;

    const ALL: Tucked = Tucked { views: true, sort: true, actions: true, ask: true, search: true };

    #[test]
    fn the_overflow_menu_offers_what_was_tucked_in_the_toolbars_order() {
        let h = home("overflow");
        let mut app = opened(&h);
        assert!(ALL.any() && !Tucked::default().any());
        app.open_overflow_menu((100.0, 40.0), ALL);
        let groups = app.menu_groups();
        assert_eq!(groups[0], View::ALL.iter().map(|&v| MenuItem::View(v)).collect::<Vec<_>>(), "the views first, as in the toolbar");
        assert_eq!(groups[1], app.sub_items(Sub::Sort), "the orders inline: no submenu over the menu's rows");
        assert!(!groups.concat().iter().any(|i| matches!(i, MenuItem::Sub(_))));
        assert_eq!(groups[2], vec![MenuItem::Hidden]);
        assert_eq!(groups[3], vec![MenuItem::Actions, MenuItem::AskFolder, MenuItem::Search]);
        assert!(app.checked(MenuItem::View(app.view)), "the view shown is checked");

        app.open_overflow_menu((0.0, 0.0), Tucked { ask: true, ..Default::default() });
        assert_eq!(app.menu_groups(), vec![vec![MenuItem::AskFolder]], "only what was tucked");
        fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn its_rows_do_what_the_tucked_controls_do() {
        let h = home("overflowrows");
        let mut app = opened(&h);
        app.open_overflow_menu((0.0, 0.0), ALL);
        assert!(app.menu_action(MenuItem::View(View::List)).is_none());
        assert_eq!(app.view, View::List);
        assert!(app.menu.is_none(), "a view chosen closes the menu");

        app.open_overflow_menu((120.0, 44.0), ALL);
        app.menu_action(MenuItem::Actions);
        let menu = app.menu.expect("the action menu in its place");
        assert_eq!(menu.at, (120.0, 44.0));
        assert!(matches!(menu.on, MenuOn::Folder | MenuOn::Items));

        app.open_overflow_menu((0.0, 0.0), ALL);
        app.menu_action(MenuItem::Search);
        assert_eq!(app.focus(), Some(crate::Focus::Search), "the search takes the keys");
        drop(app);
        fs::remove_dir_all(h).unwrap();
    }
}
