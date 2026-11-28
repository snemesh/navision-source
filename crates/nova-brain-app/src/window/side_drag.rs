// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Dragging a group's head in the sidebar to another place: a press on a
//! head waits; let go where it went down, it chooses the group's place for
//! new chats or folds the group (`nova_brain::aim`);
//! moved past [`SLOP`], the head is carried (`nova_brain::tree::Sidebar::
//! dragging`, the sidebar draws the line where it will go) and let go, the
//! group goes before the head under the pointer
//! ([`crate::ui::sidebar::arrange::drop_before`]). While carried, the
//! window draws on each move; otherwise moves draw nothing.

use super::BrainWindow;
use crate::ui::sidebar::arrange::drop_before;
use crate::ui::{BrainAction, BrainHit};
use nova_brain::tree::{Fold, GroupId};

/// How far the pointer goes, in logical px, before a press on a head is a
/// drag and not a click.
const SLOP: f32 = 4.0;

/// A press on a head, by its group (its key, #1133), and where it went down.
#[derive(Debug, Default)]
pub(super) struct HeadPress {
    held: Option<(GroupId, (f32, f32))>,
}

impl HeadPress {
    /// The press went down on `action` at `pos`: true when it is a head's,
    /// which waits for the release (or a drag).
    pub(super) fn press(&mut self, action: &BrainAction, pos: (f32, f32)) -> bool {
        match action {
            BrainAction::Fold(Fold::Group(title)) => {
                self.held = Some((title.clone(), pos));
                true
            }
            _ => false,
        }
    }
}

impl BrainWindow {
    /// The pointer moved to `pos` with a head held: true when the window
    /// must draw (a head carried).
    pub(super) fn head_drag(&mut self, pos: (f32, f32)) -> bool {
        let Some((group, from)) = &self.head_press.held else { return false };
        let carried = &mut self.app.sidebar.dragging;
        if carried.is_none() && (pos.0 - from.0).hypot(pos.1 - from.1) < SLOP {
            return false;
        }
        *carried = Some(group.clone());
        true
    }

    /// The button went up at `pos`: a head carried goes to its place; one
    /// only pressed folds its group. True when something changed.
    pub(super) fn head_release(&mut self, pos: (f32, f32)) -> bool {
        let Some((group, _)) = self.head_press.held.take() else { return false };
        match self.app.sidebar.dragging.take() {
            Some(_) => {
                let before = drop_before(&heads(&self.hits), pos.1);
                self.app.move_group(&group.key, before.as_deref(), &crate::ui::sidebar::clock());
            }
            // Only pressed: the group's place is chosen for new chats, or it folds.
            None => self.app.press_head(&group, &crate::ui::sidebar::clock()),
        }
        true
    }
}

/// The shown groups' heads in `hits`: keys and where they end, top to bottom.
fn heads(hits: &[BrainHit]) -> Vec<(String, f32)> {
    let mut heads: Vec<(String, f32)> = hits
        .iter()
        .filter_map(|h| match &h.action {
            BrainAction::Fold(Fold::Group(g)) => Some((g.key.clone(), h.rect.y + h.rect.h)),
            _ => None,
        })
        .collect();
    heads.sort_by(|a, b| a.1.total_cmp(&b.1));
    heads
}

#[cfg(test)]
mod tests {
    use super::super::tests::{click_on, draw, window};
    use super::super::Launch;
    use super::*;
    use crate::ui::sidebar::arrange::GroupAction;
    use nova_anim::RectF;
    use nova_app::{App, Button, Cx, Event};
    use nova_brain::project::Popup;
    use nova_brain::tree::Side;
    use nova_brain::SessionInfo;

    fn chat(id: u64, cwd: &str, updated: i64) -> SessionInfo {
        serde_json::from_value(serde_json::json!({ "id": id, "provider": "claude", "cwd": cwd, "state": "idle", "updated": updated })).unwrap()
    }

    /// The groups shown, by title.
    fn groups(w: &BrainWindow) -> Vec<String> {
        w.app.side(&crate::ui::sidebar::clock()).into_iter().filter_map(|l| if let Side::Head(h) = l { Some(h.title) } else { None }).collect()
    }

    fn head(w: &BrainWindow, title: &str) -> RectF {
        let group = crate::ui::sidebar::titled(&w.app, title);
        w.hits.iter().find(|h| h.action == BrainAction::Fold(Fold::Group(group.clone()))).unwrap_or_else(|| panic!("{title}'s head")).rect
    }

    #[test]
    fn a_head_dragged_moves_its_group_and_one_clicked_is_chosen_then_folds() {
        let (mut w, f) = window("drag-head", &Launch::default());
        w.app.grouping = Box::new(nova_brain::tree::ByProject { home: "/home/u".into() });
        w.app.sessions = vec![chat(1, "/home/u/projects/NovaOS", 30), chat(2, "/home/u/projects/site", 20), chat(3, "/home/u", 10)];
        draw(&mut w, &f);
        assert_eq!(groups(&w), ["NovaOS", "site", "Система"]);
        let (from, to) = (head(&w, "site"), head(&w, "NovaOS"));
        let mut cx = Cx::default();
        let at = (from.x + 40.0, from.y + 10.0);
        w.event(&mut cx, Event::Press { pos: at, button: Button::Left, clicks: 1, mods: Default::default() });
        w.event(&mut cx, Event::Motion { pos: (at.0, at.1 + 2.0), mods: Default::default() });
        assert!(w.app.sidebar.dragging.is_none(), "a twitch is no drag");
        let over = (to.x + 40.0, to.y + 4.0);
        w.event(&mut cx, Event::Motion { pos: over, mods: Default::default() });
        assert_eq!(w.app.sidebar.dragging.as_ref().map(|g| g.title.as_str()), Some("site"));
        let drawn = draw(&mut w, &f);
        assert!(drawn.iter().any(|p| matches!(p, nova_paint::Prim::Plate { id, .. } if id.contains("side-drop"))), "the line where it goes");
        w.event(&mut cx, Event::Release { pos: over, button: Button::Left, mods: Default::default() });
        assert_eq!(groups(&w), ["site", "NovaOS", "Система"], "before the head it was let go over");
        assert!(w.app.sidebar.dragging.is_none() && !w.app.sidebar.folds.is_folded(&Fold::Group(crate::ui::sidebar::titled(&w.app, "site"))), "a drag does not fold");
        draw(&mut w, &f);
        let act = BrainAction::Fold(Fold::Group(crate::ui::sidebar::titled(&w.app, "NovaOS")));
        click_on(&mut w, &act);
        let novaos = nova_paths::xdg::expand_tilde("~/projects/NovaOS").to_string_lossy().into_owned();
        assert_eq!(w.app.new_chat.cwd, novaos, "the first click chooses the group's folder for the new chat");
        assert!(!w.app.sidebar.folds.is_folded(&Fold::Group(crate::ui::sidebar::titled(&w.app, "NovaOS"))));
        // Chosen: the second click folds. A project's place here means the window read the
        // user's projects (#1057, #1188; #1271 was a branch begun before those fixes).
        let chosen = nova_brain::aim::Place::Folder(novaos.clone());
        assert_eq!((w.app.sidebar.aim.as_ref(), w.app.new_place()), (Some(&chosen), chosen.clone()), "the first click chose the folder, nothing else");
        draw(&mut w, &f);
        let act = BrainAction::Fold(Fold::Group(crate::ui::sidebar::titled(&w.app, "NovaOS")));
        click_on(&mut w, &act);
        let place = (w.app.sidebar.aim.clone(), w.app.new_place(), w.app.new_project.clone());
        assert!(w.app.sidebar.folds.is_folded(&Fold::Group(crate::ui::sidebar::titled(&w.app, "NovaOS"))), "the next click folds, on release: {place:?}");
    }

    /// The test above, alone in a process of its own, on a machine whose
    /// user has a project in `~/projects/NovaOS`: the window of a test reads
    /// none of the user's projects (#1188, #1057). It did, in the
    /// background, and the first click then chose the project instead of the
    /// folder, so the second chose again instead of folding — mostly when
    /// the test ran alone, as the read had landed by then.
    #[test]
    fn a_head_clicked_twice_folds_on_a_machine_with_projects() {
        let home = std::env::temp_dir().join(format!("nova-brain-side-drag-{}", std::process::id()));
        let config = home.join(".config");
        let project = home.join("projects/NovaOS");
        std::fs::create_dir_all(config.join("nova")).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        let catalog = serde_json::json!({ "projects": [{ "id": "p1", "name": "NovaOS", "folders": [project] }] });
        std::fs::write(config.join("nova/projects.json"), catalog.to_string()).unwrap();
        let test = "window::side_drag::tests::a_head_dragged_moves_its_group_and_one_clicked_is_chosen_then_folds";
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args([test, "--exact", "--test-threads=1"])
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", &config)
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&home);
        let (out, err) = (String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
        assert!(run.status.success() && out.contains("ok. 1 passed"), "alone, with the user's projects: {}\n{out}\n{err}", run.status);
    }

    #[test]
    fn a_folder_s_menu_hides_it_and_skrytye_shows_it_again() {
        let (mut w, f) = window("hide-group", &Launch::default());
        w.app.grouping = Box::new(nova_brain::tree::ByProject { home: "/home/u".into() });
        w.app.sessions = vec![chat(1, "/home/u/projects/NovaOS", 30), chat(2, "/home/u/projects/site", 20)];
        draw(&mut w, &f);
        // A right click on the folder's head: its menu.
        let site = crate::ui::sidebar::titled(&w.app, "site");
        let r = head(&w, "site");
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Press { pos: (r.x + 40.0, r.y + 10.0), button: Button::Right, clicks: 1, mods: Default::default() });
        assert!(matches!(&w.app.projects.popup, Some(Popup::Group { group, .. }) if group.title == "site"));
        draw(&mut w, &f);
        assert!(w.hits.iter().all(|h| h.action != BrainAction::Group(GroupAction::Down(crate::ui::sidebar::titled(&w.app, "site")))), "the last one has no «ниже»");
        let act = BrainAction::Group(GroupAction::Up(crate::ui::sidebar::titled(&w.app, "site")));
        click_on(&mut w, &act);
        assert!(w.app.projects.popup.is_none(), "an item closes the menu");
        assert_eq!(groups(&w), ["site", "NovaOS"]);
        draw(&mut w, &f);
        let act = BrainAction::Group(GroupAction::Menu(crate::ui::sidebar::titled(&w.app, "site")));
        click_on(&mut w, &act);
        draw(&mut w, &f);
        let act = BrainAction::Group(GroupAction::Down(crate::ui::sidebar::titled(&w.app, "site")));
        click_on(&mut w, &act);
        draw(&mut w, &f);
        let act = BrainAction::Group(GroupAction::Menu(crate::ui::sidebar::titled(&w.app, "NovaOS")));
        click_on(&mut w, &act);
        draw(&mut w, &f);
        let act = BrainAction::Group(GroupAction::Down(crate::ui::sidebar::titled(&w.app, "NovaOS")));
        click_on(&mut w, &act);
        assert_eq!(groups(&w), ["site", "NovaOS"]);
        draw(&mut w, &f);
        let act = BrainAction::Group(GroupAction::Menu(crate::ui::sidebar::titled(&w.app, "site")));
        click_on(&mut w, &act);
        draw(&mut w, &f);
        let act = BrainAction::Group(GroupAction::Hide(crate::ui::sidebar::titled(&w.app, "site")));
        click_on(&mut w, &act);
        assert_eq!(groups(&w), ["NovaOS"]);
        assert!(w.app.side(&crate::ui::sidebar::clock()).contains(&Side::Hidden { count: 1, open: false, waiting: false }));
        draw(&mut w, &f);
        assert!(w.hits.iter().all(|h| h.action != BrainAction::Select(2)), "its chats hidden too");
        click_on(&mut w, &BrainAction::Fold(Fold::Hidden));
        draw(&mut w, &f);
        // Under the pointer its line is lit and says «Вернуть».
        let show = BrainAction::Group(GroupAction::Show(site.clone()));
        let r = w.hits.iter().find(|h| h.action == show).expect("its head").rect;
        let mut cx = Cx::default();
        w.event(&mut cx, Event::Motion { pos: (r.x + 20.0, r.y + r.h / 2.0), mods: Default::default() });
        assert!(cx.redraws(), "the pointer came onto it");
        let drawn = draw(&mut w, &f);
        assert!(drawn.iter().any(|p| matches!(p, nova_paint::Prim::Text { text, .. } if text == "Вернуть")));
        click_on(&mut w, &show);
        assert_eq!(groups(&w), ["site", "NovaOS"], "back in its place");
        let keys: Vec<String> = ["site", "NovaOS"].iter().map(|t| crate::ui::sidebar::titled(&w.app, t).key).collect();
        assert_eq!(w.app.sidebar.keeper.0.load().order, keys, "kept, by key");
    }

    #[test]
    fn only_a_head_waits_and_heads_read_top_to_bottom() {
        let mut p = HeadPress::default();
        assert!(!p.press(&BrainAction::Select(1), (0.0, 0.0)));
        let id = |t: &str| GroupId { key: format!("folder:{t}"), title: t.into() };
        assert!(p.press(&BrainAction::Fold(Fold::Group(id("NovaOS"))), (5.0, 5.0)));
        assert!(!p.press(&BrainAction::Fold(Fold::Tasks(3)), (0.0, 0.0)) && p.held.is_some(), "a dispatcher's triangle folds at once");
        let hit = |y: f32, t: &str| BrainHit { rect: RectF::new(0.0, y, 200.0, 30.0), action: BrainAction::Fold(Fold::Group(id(t))), glass: false };
        let hits = [hit(300.0, "Система"), hit(100.0, "NovaOS"), BrainHit { rect: RectF::new(0.0, 0.0, 200.0, 600.0), action: BrainAction::Sidebar, glass: false }];
        assert_eq!(heads(&hits), [("folder:NovaOS".to_string(), 130.0), ("folder:Система".to_string(), 330.0)], "by key");
    }
}
