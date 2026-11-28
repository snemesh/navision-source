// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a new chat goes, as the sidebar says: a press on a project's or a
//! folder's head chooses it (the composer of the new chat moves there at
//! once), «Новый чат» starts in the place of the chat shown, else in the
//! one chosen last, and a folder picked in the composer that lies in a
//! project joins its chat to that project. So the sidebar and the composer
//! never name two different places.

use crate::tree::{side_list, Clock, Fold, Group, GroupId, Side};
use crate::BrainApp;

/// A place new chats run in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// The user's project, by id: its main folder, its tasks' agent.
    Project(String),
    /// A folder outside projects.
    Folder(String),
}

impl Place {
    /// The place of a group's head; `None` for a day, the cloud and another
    /// computer's folder (its head does not say the path whole).
    pub fn of_head(head: &Group) -> Option<Place> {
        if let Some(id) = &head.project {
            return Some(Place::Project(id.clone()));
        }
        if head.remote || crate::cloud::is_head(head) {
            return None;
        }
        if head.is_system() {
            return std::env::var("HOME").ok().filter(|h| !h.is_empty()).map(Place::Folder);
        }
        let detail = head.detail.trim();
        (detail.starts_with('/') || detail.starts_with('~')).then(|| Place::Folder(nova_paths::xdg::expand_tilde(detail).to_string_lossy().into_owned()))
    }
}

impl BrainApp {
    /// The place of chat `id`: its project as the service counts it
    /// ([`nova_agent::projects::member`], #1134), else its folder.
    pub fn place_of(&self, id: u64) -> Option<Place> {
        let s = self.sessions.iter().find(|s| s.id == id)?;
        let project = self.projects.of_session(s, &self.sessions);
        Some(match project {
            Some(p) => Place::Project(p),
            None => Place::Folder(s.cwd.clone()),
        })
    }

    /// The place the new chat about to be sent runs in.
    pub fn new_place(&self) -> Place {
        match &self.new_project {
            Some(p) => Place::Project(p.clone()),
            None => Place::Folder(self.new_chat.cwd.clone()),
        }
    }

    /// Where «Новый чат» starts: the shown chat's place, else the one chosen
    /// in the sidebar, else the new chat's own.
    pub fn next_place(&self) -> Place {
        // A session only read stands in a folder it never ran in: the chosen place is the new chat's.
        let shown = self.current.filter(|_| !self.read_only());
        shown.and_then(|id| self.place_of(id)).or_else(|| self.sidebar.aim.clone()).unwrap_or_else(|| self.new_place())
    }

    /// «Новый чат» (and ⌘N, the shown chat archived): a new chat in the
    /// shown chat's place, else in the one chosen ([`Self::next_place`]).
    pub fn new_here(&mut self) {
        let place = self.next_place();
        self.start_new_in(place);
    }

    /// A new chat in `place`, chosen in the sidebar from now on.
    pub fn start_new_in(&mut self, place: Place) {
        let cwd = match &place {
            Place::Folder(f) => Some(f.clone()),
            Place::Project(_) => None,
        };
        self.start_new(cwd);
        self.aim_new(place.clone());
        self.sidebar.aim = Some(place);
    }

    /// The new chat (none shown) runs in `place`: a project's new chat takes
    /// its main folder and agent; a folder leaves a project's agent behind.
    /// The draft stays as typed.
    pub fn aim_new(&mut self, place: Place) {
        if self.current.is_some() || self.new_place() == place {
            return;
        }
        match place {
            Place::Project(id) => self.new_chat_in(&id),
            Place::Folder(folder) => match self.projects.holding(&folder) {
                // A project's folder: its chat, in that folder.
                Some(id) => {
                    if self.new_project.as_deref() != Some(id.as_str()) {
                        self.new_chat_in(&id);
                    }
                    self.new_chat.cwd = folder;
                }
                // Out of a project: its agent goes with it.
                None if self.new_project.is_some() => self.start_new(Some(folder)),
                None => self.new_chat.cwd = folder,
            },
        }
    }

    /// A press on the head of `group` (as the list shows it at `clock`; by
    /// its key, never its title, #1133): its place becomes the sidebar's
    /// choice and the new chat's. A press on the head already chosen folds
    /// the group or opens it; the first one opens it, so the chats of the
    /// place chosen are seen.
    pub fn press_head(&mut self, group: &GroupId, clock: &Clock) {
        let fold = Fold::Group(group.clone());
        // The heads the sidebar draws: a group of none but the CLIs' past sessions too.
        let lines = crate::history::with_pasts(side_list(&self.sessions, clock, "", self.grouping.as_ref()), self, clock);
        let head = lines.iter().find_map(|l| match l {
            Side::Head(h) if h.key() == group.key => Some(h.clone()),
            _ => None,
        });
        let head = head.or_else(|| self.grouping.heads().into_iter().find(|h| h.key() == group.key));
        // A folder no longer there (its sessions' service says so) is no place to start in: the press folds.
        let place = head.as_ref().and_then(Place::of_head).filter(|p| !self.is_gone(p));
        // Chosen already: the sidebar's choice, and the new chat's when it is shown.
        let chosen = |a: &Self, p: &Place| a.sidebar.aim.as_ref() == Some(p) && (a.current.is_some() || a.new_place() == *p);
        match place {
            Some(place) if !chosen(self, &place) => {
                self.sidebar.aim = Some(place.clone());
                self.sidebar.folds.open(&fold);
                self.aim_new(place);
            }
            _ => self.toggle_fold(fold),
        }
    }

    /// Whether `place` is a folder that is no longer there, as the CLIs'
    /// sessions in it say ([`nova_agent::history::Past::gone`]); the window
    /// does not look at the disk itself.
    pub fn is_gone(&self, place: &Place) -> bool {
        let Place::Folder(folder) = place else { return false };
        let folder = folder.trim_end_matches('/');
        self.pasts.list.iter().any(|p| p.gone && p.cwd.trim_end_matches('/') == folder)
    }

    /// The place chosen in the sidebar that the new chat shown runs in: its
    /// head is drawn chosen. None while a chat is shown.
    pub fn chosen_head(&self) -> Option<&Place> {
        self.sidebar.aim.as_ref().filter(|p| self.current.is_none() && **p == self.new_place())
    }

    /// Whether `head` is the chosen one ([`Self::chosen_head`]).
    pub fn is_chosen_head(&self, head: &Group) -> bool {
        self.chosen_head().is_some_and(|p| Place::of_head(head).as_ref() == Some(p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Autonomy, NewChat, Provider};
    use nova_agent::projects::{AgentChoice, Project};
    use nova_agent::wire::SessionInfo;
    use std::sync::Arc;

    const CLOCK: Clock = Clock { now_ms: 1_800_000_000_000, offset_s: 0 };

    fn app() -> BrainApp {
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/home/u/projects".into(), profile: None };
        let a = BrainApp::new("/nonexistent/nova-brain-aim.sock".into(), chat, Arc::new(|| {}));
        let mut p = Project { id: "p1".into(), name: "NovaOS".into(), folders: vec!["/home/u/projects/NovaOS".into()], ..Project::default() };
        p.roles.tasks = Some(AgentChoice::new(Provider::CODEX));
        a.projects.know(vec![p]);
        a
    }

    /// The group the sidebar shows with `title` (the first such).
    fn titled(a: &BrainApp, title: &str) -> GroupId {
        let lines = crate::history::with_pasts(side_list(&a.sessions, &CLOCK, "", a.grouping.as_ref()), a, &CLOCK);
        let heads = lines.into_iter().filter_map(|l| if let Side::Head(h) = l { Some(h) } else { None });
        heads.chain(a.grouping.heads()).find(|h| h.title == title).unwrap_or_else(|| panic!("a head {title}")).id()
    }

    fn chat(id: u64, cwd: &str, project: Option<&str>) -> SessionInfo {
        let mut s: SessionInfo = serde_json::from_value(serde_json::json!({ "id": id, "provider": Provider::CLAUDE, "cwd": cwd, "state": "idle" })).unwrap();
        s.project = project.map(String::from);
        s.updated = CLOCK.now_ms;
        s
    }

    #[test]
    fn a_group_of_none_but_past_sessions_is_chosen_too() {
        let mut a = app();
        a.current = None;
        let past = |id: &str| crate::history::Past {
            provider: Provider::CLAUDE,
            id: id.into(),
            cwd: "/home/u/projects/shot".into(),
            title: format!("про {id}"),
            started: 0,
            updated: CLOCK.now_ms,
            branch: None,
            origin: crate::history::Origin::Terminal,
            named: false,
            filed: None,
            gone: false,
        };
        a.pasts.list = vec![past("a"), past("b")];
        a.press_head(&titled(&a, "shot"), &CLOCK);
        assert_eq!(a.new_chat.cwd, "/home/u/projects/shot", "the composer moves to the group's folder");
        assert_eq!(a.chosen_head(), Some(&Place::Folder("/home/u/projects/shot".into())));
        assert!(!a.sidebar.folds.is_folded(&Fold::Group(titled(&a, "shot"))), "opened, not folded");
    }

    #[test]
    fn a_group_whose_folder_is_gone_only_folds() {
        let mut a = app();
        a.current = None;
        let past = crate::history::Past {
            provider: Provider::CLAUDE,
            id: "a".into(),
            cwd: "/home/u/projects/shot".into(),
            title: "про a".into(),
            started: 0,
            updated: CLOCK.now_ms,
            branch: None,
            origin: crate::history::Origin::Terminal,
            named: false,
            filed: None,
            gone: true,
        };
        a.pasts.list = vec![past];
        a.press_head(&titled(&a, "shot"), &CLOCK);
        assert_eq!(a.new_chat.cwd, "/home/u/projects", "the composer stays where it was");
        assert_eq!(a.chosen_head(), None);
        assert!(a.sidebar.folds.is_folded(&Fold::Group(titled(&a, "shot"))), "the press folds it");
    }

    #[test]
    fn a_project_pressed_in_the_sidebar_moves_the_new_chat_there() {
        let mut a = app();
        a.current = None;
        a.composer.draft = crate::Draft::new("почини баг");
        a.press_head(&titled(&a, "NovaOS"), &CLOCK);
        assert_eq!((a.new_chat.cwd.as_str(), a.new_project.as_deref(), a.new_chat.provider), ("/home/u/projects/NovaOS", Some("p1"), Provider::CODEX));
        assert_eq!(a.composer.draft.text(), "почини баг", "the draft stays");
        assert_eq!(a.chosen_head(), Some(&Place::Project("p1".into())), "its head is drawn chosen");
        assert!(!a.sidebar.folds.is_folded(&Fold::Group(titled(&a, "NovaOS"))), "opened, not folded");
        a.press_head(&titled(&a, "NovaOS"), &CLOCK);
        assert!(a.sidebar.folds.is_folded(&Fold::Group(titled(&a, "NovaOS"))), "the second press folds it");
        assert_eq!(a.new_project.as_deref(), Some("p1"));
    }

    #[test]
    fn a_folder_pressed_leaves_the_project_and_its_agent() {
        let mut a = app();
        a.current = None;
        a.sessions = vec![chat(3, "/srv/blog", None)];
        a.press_head(&titled(&a, "NovaOS"), &CLOCK);
        let blog = a.grouping.group(&a.sessions[0], &CLOCK).id();
        a.press_head(&blog, &CLOCK);
        assert_eq!((a.new_chat.cwd.as_str(), a.new_project.as_deref(), a.new_chat.provider), ("/srv/blog", None, Provider::CLAUDE));
    }

    #[test]
    fn a_head_pressed_while_a_chat_is_shown_waits_for_the_new_chat() {
        let mut a = app();
        a.sessions = vec![chat(7, "/srv/blog", None)];
        a.current = Some(7);
        a.press_head(&titled(&a, "NovaOS"), &CLOCK);
        assert_eq!((a.current, a.new_project.as_deref()), (Some(7), None), "the chat stays shown");
        assert_eq!(a.chosen_head(), None, "no head chosen over a shown chat");
        a.current = None;
        let next = a.next_place();
        assert_eq!(next, Place::Project("p1".into()), "«Новый чат» goes to the project chosen");
    }

    #[test]
    fn a_new_chat_from_a_shown_chat_starts_in_its_place() {
        let mut a = app();
        a.sessions = vec![chat(7, "/home/u/projects/NovaOS/crates", None), chat(8, "/srv/blog", None)];
        a.current = Some(7);
        assert_eq!(a.next_place(), Place::Project("p1".into()), "a chat in a project's folder is the project's");
        a.current = Some(8);
        assert_eq!(a.next_place(), Place::Folder("/srv/blog".into()));
        a.current = Some(7);
        a.new_here();
        assert_eq!((a.current, a.new_chat.cwd.as_str(), a.new_project.as_deref()), (None, "/home/u/projects/NovaOS", Some("p1")));
        assert_eq!(a.chosen_head(), Some(&Place::Project("p1".into())), "and the project's head is chosen");
    }

    #[test]
    fn a_session_only_read_sends_nothing_and_a_new_chat_leaves_its_folder() {
        let mut a = app();
        let mut read = chat(7, "/srv/blog", None);
        read.past_only = true;
        a.sessions = vec![read, chat(8, "/srv/shop", None)];
        a.sidebar.aim = Some(Place::Folder("/srv/shop".into()));
        a.current = Some(7);
        a.composer.draft = crate::Draft::new("дальше");
        assert!(a.read_only() && !a.can_send(), "a message to it has nowhere to go");
        assert_eq!(a.next_place(), Place::Folder("/srv/shop".into()), "the folder it stands in is not the new chat's");
        a.current = Some(8);
        assert!(!a.read_only() && a.can_send(), "another chat is as it was");
    }

    #[test]
    fn archiving_the_shown_chat_opens_a_new_one_in_its_place() {
        let mut a = app();
        a.sessions = vec![chat(7, "/srv/blog", None)];
        a.current = Some(7);
        a.close(7);
        assert_eq!((a.current, a.new_chat.cwd.as_str()), (None, "/srv/blog"));
    }

    #[test]
    fn a_folder_picked_in_a_project_joins_it_and_one_outside_leaves_it() {
        let mut a = app();
        a.current = None;
        a.aim_new(Place::Folder("/home/u/projects/NovaOS/docs".into()));
        assert_eq!((a.new_chat.cwd.as_str(), a.new_project.as_deref()), ("/home/u/projects/NovaOS/docs", Some("p1")));
        a.aim_new(Place::Folder("/srv/blog".into()));
        assert_eq!((a.new_chat.cwd.as_str(), a.new_project.as_deref(), a.new_chat.provider), ("/srv/blog", None, Provider::CLAUDE));
    }

    #[test]
    fn two_heads_of_one_title_are_two_places() {
        // /srv/www and /var/www (#1133): the second is pressed.
        let mut a = app();
        a.current = None;
        a.sessions = vec![chat(1, "/srv/www", None), chat(2, "/var/www", None)];
        let var = a.grouping.group(&a.sessions[1], &CLOCK);
        let srv = a.grouping.group(&a.sessions[0], &CLOCK);
        assert_eq!((srv.title.as_str(), var.title.as_str()), ("www", "www"));
        a.press_head(&var.id(), &CLOCK);
        assert_eq!(a.new_chat.cwd, "/var/www", "the press chose the head pressed");
        a.press_head(&var.id(), &CLOCK);
        assert!(a.sidebar.folds.is_folded(&Fold::Group(var.id())) && !a.sidebar.folds.is_folded(&Fold::Group(srv.id())), "only it folds");
    }

    #[test]
    fn a_chat_in_a_claude_desktop_worktree_starts_the_next_in_its_project() {
        // #1134: the service counts it NovaOS's; «Новый чат» from it does too.
        let mut a = app();
        a.sessions = vec![chat(7, "/home/u/projects/NovaOS-382a17e7dbb51f39/wt", None)];
        a.current = Some(7);
        assert_eq!(a.next_place(), Place::Project("p1".into()));
    }
}
