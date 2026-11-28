// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The CLIs' sessions put away, in the window ([`crate::ui::shelf`]): a
//! press of a row's menu, a group's items or the sweep's card; a right
//! click on a session's row opens its menu ([`super::BrainWindow::project_menu_at`]).

use super::BrainWindow;
use crate::ui::BrainAction;

impl BrainWindow {
    /// A press of the sessions put away: true when it was one.
    pub(super) fn shelf_act(&mut self, action: &BrainAction, pos: (f32, f32)) -> bool {
        let BrainAction::Shelf(act) = action else { return false };
        crate::ui::shelf::act(&mut self.app, act.clone(), pos);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{click_on, draw, spot, window};
    use super::super::Launch;
    use crate::ui::shelf::ShelfAct;
    use crate::ui::sidebar::history::HistoryAction;
    use crate::ui::BrainAction;
    use nova_agent::history::Filed;
    use nova_app::{App, Button, Cx, Event};
    use nova_brain::history::{Origin, Past};
    use nova_brain::project::Popup;
    use nova_brain::shelf::hands::Hands;
    use nova_brain::shelf::store::MemoryStore;
    use nova_brain::tree::Fold;
    use nova_brain::Provider;
    use std::sync::{Arc, Mutex};

    /// This computer as a test sees it: the app's archive written down.
    #[derive(Default)]
    struct Fake(Mutex<Vec<(String, bool)>>);

    impl Hands for Fake {
        fn archive(&self, _: Provider, id: &str, archived: bool) -> Result<(), String> {
            self.0.lock().unwrap().push((id.into(), archived));
            Ok(())
        }
    }

    /// A Claude Desktop session of project web, `days` old.
    fn desktop(id: &str, days: i64) -> Past {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        let filed = Filed { project: "/home/u/projects/web".into(), parent: None, hidden: false, away: false };
        let updated = now - days * 86_400_000;
        Past { provider: Provider::CLAUDE, id: id.into(), cwd: "/home/u/projects/web".into(), title: format!("Отклик {id}"), started: updated, updated, branch: None, origin: Origin::Desktop, named: true, filed: Some(filed), gone: false }
    }

    fn right_click(w: &mut super::BrainWindow, action: &BrainAction) {
        let pos = spot(w, action);
        w.event(&mut Cx::default(), Event::Press { pos, button: Button::Right, clicks: 1, mods: Default::default() });
    }

    /// The id of group web, as its head is drawn.
    fn web(w: &super::BrainWindow) -> nova_brain::tree::GroupId {
        w.hits.iter().find_map(|h| match &h.action {
            BrainAction::Fold(Fold::Group(g)) if g.title == "web" => Some(g.clone()),
            _ => None,
        }).expect("web's head")
    }

    fn rows(w: &super::BrainWindow) -> usize {
        w.hits.iter().filter(|h| matches!(h.action, BrainAction::History(HistoryAction::Resume(_)))).count()
    }

    #[test]
    fn a_desktop_session_goes_to_the_archive_from_its_row_and_comes_back() {
        let (mut w, mut f) = window("shelf-row", &Launch::default());
        w.app.grouping = Box::new(nova_brain::tree::ByProject { home: "/home/u".into() });
        w.app.pasts.list = vec![desktop("new", 1), desktop("a", 14)];
        let hands = Arc::new(Fake::default());
        w.app.keep_shelf(Box::new(MemoryStore::default()), hands.clone());
        draw(&mut w, &f);
        assert_eq!(rows(&w), 2);
        // A right click on its row: its menu.
        right_click(&mut w, &BrainAction::History(HistoryAction::Resume(1)));
        assert!(matches!(&w.app.projects.popup, Some(Popup::Past { id, .. }) if id == "a"));
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Shelf(ShelfAct::PutAway("a".into())));
        assert!(w.app.projects.popup.is_none(), "the item closes the menu");
        draw(&mut w, &f);
        assert_eq!(rows(&w), 1, "gone from the sidebar");
        f.quiet(&mut w);
        assert_eq!(*hands.0.lock().unwrap(), [("a".to_string(), true)], "Claude Desktop's own archive is set");
        // The group's menu shows those put away; the row's menu brings it back.
        let group = web(&w);
        right_click(&mut w, &BrainAction::Fold(Fold::Group(group.clone())));
        draw(&mut w, &f);
        let show = BrainAction::Shelf(ShelfAct::ShowHidden(group.clone()));
        assert_eq!(crate::window::access::spec(&w.app, false, &show).and_then(|s| s.name), Some(nova_brain::words::shelf::show_hidden(1)));
        click_on(&mut w, &show);
        draw(&mut w, &f);
        assert_eq!(rows(&w), 2, "shown in the group's «История»");
        w.app.toggle_shelved_shown(&group);
        // Its group gone with it or not, a search finds it.
        w.app.toggle_search();
        w.app.search.as_mut().unwrap().field.type_text("отклик a");
        draw(&mut w, &f);
        assert_eq!(rows(&w), 1, "the search finds what is put away");
        right_click(&mut w, &BrainAction::History(HistoryAction::Resume(1)));
        draw(&mut w, &f);
        click_on(&mut w, &BrainAction::Shelf(ShelfAct::BringBack("a".into())));
        assert!(!w.app.shelf().hides(&w.app.pasts.list[1]), "back from the archive");
    }

    #[test]
    fn a_groups_item_hides_its_sessions_at_once_and_the_note_brings_them_back() {
        let (mut w, f) = window("shelf-sweep", &Launch::default());
        w.app.grouping = Box::new(nova_brain::tree::ByProject { home: "/home/u".into() });
        w.app.pasts.list = vec![desktop("new", 1), desktop("old", 20)];
        w.app.keep_shelf(Box::new(MemoryStore::default()), Arc::new(Fake::default()));
        draw(&mut w, &f);
        assert_eq!(rows(&w), 2);
        let group = web(&w);
        right_click(&mut w, &BrainAction::Fold(Fold::Group(group.clone())));
        draw(&mut w, &f);
        let sweep = BrainAction::Shelf(ShelfAct::Sweep(group.clone()));
        assert_eq!(crate::window::access::spec(&w.app, false, &sweep).and_then(|s| s.name), Some(nova_brain::words::shelf::menu_sweep().to_string()));
        click_on(&mut w, &sweep);
        assert!(w.app.projects.popup.is_none(), "no card: the item closes its menu and acts");
        // No service in a test: its red line would stand where the note is.
        w.app.status = None;
        draw(&mut w, &f);
        assert_eq!(rows(&w), 0, "both in the group's «История», shut");
        let undo = BrainAction::Shelf(ShelfAct::Undo);
        assert_eq!(crate::window::access::spec(&w.app, false, &undo).and_then(|s| s.name), Some(nova_brain::words::shelf::undo().to_string()));
        click_on(&mut w, &undo);
        draw(&mut w, &f);
        assert_eq!(rows(&w), 2, "«Вернуть» on the note brings them back");
    }
}
