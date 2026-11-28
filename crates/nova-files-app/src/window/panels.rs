// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Clicks and hovers on what floats over the list and on the bars' new
//! controls: a list column head orders by it, the path bar takes an
//! address, a heading of the sidebar or of «Свойства» folds its section,
//! the boxes of «Свойства» change permissions, its «Открывать в программе»
//! chooses the file's program, and the menu's row
//! under the pointer lights up; a submenu opens as the pointer goes over
//! its row (and closes over another row of the menu).

use crate::ui::FileAction;
use nova_files::{FilesApp, MenuItem};

/// A press on one of these controls.
pub(super) fn press(app: &mut FilesApp, action: &FileAction) {
    match *action {
        FileAction::SortBy(by) => app.sort_by(by),
        FileAction::GoTo => app.start_goto(),
        FileAction::Perm(bit) => app.toggle_perm(bit),
        FileAction::PropsExec => app.toggle_exec(),
        FileAction::PropsRecursive(on) => app.set_props_recursive(on),
        FileAction::Section(i) => app.fold(i),
        FileAction::PropsSection(i) => app.fold_props(i),
        FileAction::Programs => app.toggle_programs(),
        FileAction::Program(i) => app.choose_program(Some(i), false),
        FileAction::ProgramForAll => app.choose_program(None, true),
        _ => {}
    }
}

/// The pointer is over `hit`: a row of the menu lights up, a submenu row
/// opens its submenu, another row of the menu closes it. True when the
/// menu changed.
pub(super) fn hover(app: &mut FilesApp, hit: Option<&FileAction>) -> bool {
    let Some(menu) = app.menu else { return false };
    let item = match hit {
        Some(FileAction::Menu(item)) => *item,
        _ => return app.light_menu(None),
    };
    let lit = app.light_menu(Some(item));
    let sub = match item {
        MenuItem::Sub(s) => Some(s),
        // A row of the submenu itself keeps it open.
        item if menu.sub.is_some_and(|s| app.sub_items(s).contains(&item)) => return lit,
        _ => None,
    };
    if sub == menu.sub {
        return lit;
    }
    app.open_sub(sub);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_files::{SortBy, Sub};
    use std::fs;

    #[test]
    fn submenus_follow_the_pointer() {
        let d = std::env::temp_dir().join(format!("nova-files-submenus-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.open_folder_menu(0, (0.0, 0.0));
        assert!(hover(&mut app, Some(&FileAction::Menu(MenuItem::Sub(Sub::Sort)))));
        assert_eq!(app.menu.unwrap().sub, Some(Sub::Sort));
        assert!(!hover(&mut app, Some(&FileAction::Menu(MenuItem::Sub(Sub::Sort)))), "the same row again changes nothing");
        assert!(hover(&mut app, Some(&FileAction::Menu(MenuItem::SortBy(SortBy::Size)))), "its rows light up");
        assert_eq!(app.menu.unwrap().sub, Some(Sub::Sort), "and keep it");
        assert_eq!(app.menu.unwrap().hot, Some(MenuItem::SortBy(SortBy::Size)));
        assert!(hover(&mut app, Some(&FileAction::Menu(MenuItem::Hidden))));
        assert_eq!(app.menu.unwrap().sub, None, "another row of the menu closes it");
        assert!(hover(&mut app, Some(&FileAction::Nothing)), "off the rows nothing is lit");
        assert_eq!(app.menu.unwrap().hot, None);
        assert!(!hover(&mut app, None));
        press(&mut app, &FileAction::SortBy(SortBy::Modified));
        assert_eq!(app.pane().sort().by, SortBy::Modified);
        drop(app);
        fs::remove_dir_all(d).unwrap();
    }
}
