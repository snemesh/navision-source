// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shown chat's folder (#1010): noticed gone when the chat is shown and
//! before a message goes — on the worker's thread, which looks at the disk
//! ([`nova_agent::gone`]); nothing polls — and the chat moved: its folder
//! made again where it was, another one, the home folder
//! ([`nova_agent::wire::Request::Relocate`]). The composer shows the folder
//! that went and those choices ([`BrainApp::folder_gone`]); the folder
//! chip's menu has them for any chat on this computer.

use crate::{io::Req, BrainApp};

/// A chat's folder that is not there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gone {
    pub id: u64,
    pub cwd: String,
    /// It was a worktree of a repository that is there: it can be made again.
    pub remake: bool,
}

/// What the window knows of the shown chat's folder.
#[derive(Debug, Default)]
pub(crate) struct Folder {
    gone: Option<Gone>,
    /// The chat whose move the service is making.
    moving: Option<u64>,
    /// The chat whose folder was last looked at: one shown before the list
    /// told its folder (a window opened on it) is looked at once it does.
    looked: Option<u64>,
}

impl BrainApp {
    /// The shown chat's folder that went, as last looked at. A session only
    /// read ([`BrainApp::read_only`]) has a note of its own and goes nowhere.
    pub fn folder_gone(&self) -> Option<&Gone> {
        let s = self.current_info().filter(|s| !s.past_only)?;
        self.folder.gone.as_ref().filter(|g| g.id == s.id && g.cwd == s.cwd)
    }

    /// The shown chat is being moved to another folder.
    pub fn moving_folder(&self) -> bool {
        self.current.is_some() && self.folder.moving == self.current
    }

    /// Look whether the shown chat's folder is there (on the worker).
    pub(crate) fn look_at_folder(&mut self) {
        let Some((id, cwd)) = self.current_info().filter(|s| !s.past_only).map(|s| (s.id, s.cwd.clone())) else { return };
        self.folder.looked = Some(id);
        if crate::remote::of(&cwd).is_none() {
            self.ask(Req::Look { id, cwd });
        }
    }

    /// After news of the list: the shown chat's folder, if it was not
    /// looked at yet (the window opened on it before the list came).
    pub(crate) fn look_once_known(&mut self) {
        if self.current.is_some() && self.folder.looked != self.current {
            self.look_at_folder();
        }
    }

    /// The folder the worker is to look at before a message to chat `id`
    /// goes: none for a host's chat.
    pub(crate) fn look_before_saying(&self, id: u64) -> Option<String> {
        self.sessions.iter().find(|s| s.id == id).map(|s| s.cwd.clone()).filter(|c| crate::remote::of(c).is_none())
    }

    /// A message of the window's own (a pane's, the conversation's) to chat
    /// `id`, its folder looked at first.
    pub(crate) fn say_plain(&mut self, id: u64, text: String) {
        let look = self.look_before_saying(id);
        self.ask(Req::Say { id, text, attachments: Vec::new(), follow: Default::default(), aside: None, look });
    }

    /// Move the shown chat to `cwd` from its agent's next start.
    pub fn move_chat(&mut self, cwd: String) {
        self.relocate(cwd, false);
    }

    /// «Забрать»: the shown task's lease on the user's desktop ends now (`nova_agent::user_desk`), by the user's own door.
    pub fn take_desk_back(&mut self) {
        let Some(task) = self.current_info().filter(|i| i.user_desk.is_some()).map(|i| i.id) else { return };
        self.ask(Req::Plain(nova_agent::wire::Request::UserDesk { act: nova_agent::user_desk::Act::Revoke { task } }));
    }

    /// Make the shown chat's folder that went again where it was.
    pub fn remake_folder(&mut self) {
        if let Some(cwd) = self.folder_gone().filter(|g| g.remake).map(|g| g.cwd.clone()) {
            self.relocate(cwd, true);
        }
    }

    fn relocate(&mut self, cwd: String, remake: bool) {
        self.menu.open = false;
        let Some(id) = self.current.filter(|_| !self.moving_folder()) else { return };
        self.folder.moving = Some(id);
        self.status = None;
        self.ask(Req::Relocate { id, cwd, remake });
    }

    /// The worker looked at chat `id`'s folder `cwd`: `remake` is `None`
    /// when it is there (public for the window's tests: what it shows of it).
    pub fn folder_looked(&mut self, id: u64, cwd: String, remake: Option<bool>) {
        match remake {
            Some(remake) => self.folder.gone = Some(Gone { id, cwd, remake }),
            None if self.folder.gone.as_ref().is_some_and(|g| g.id == id) => self.folder.gone = None,
            None => {}
        }
    }

    /// The service moved chat `id` to `moved` (or said why not).
    pub(crate) fn chat_moved(&mut self, id: u64, moved: Result<String, String>) {
        if self.folder.moving == Some(id) {
            self.folder.moving = None;
        }
        match moved {
            Ok(cwd) => {
                if self.folder.gone.as_ref().is_some_and(|g| g.id == id) {
                    self.folder.gone = None;
                }
                // Shown at once; the list says it too.
                if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) {
                    s.cwd = cwd;
                }
            }
            Err(why) => self.status = Some(why),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::io::Res;
    use crate::{Autonomy, Provider, Role, SessionInfo, State};

    fn chat(id: u64, cwd: &str) -> SessionInfo {
        SessionInfo { goal: None, talk: false,
            remote: None,
            account: None,
            id, provider: Provider::CLAUDE, cwd: cwd.into(), model: None, autonomy: Autonomy::Ask, effort: None, profile: None, title: "t".into(),
            state: State::Idle, agent_session: None, created: 0, updated: 0, plan: None, role: Role::Chat, parent: None, voice_of: None, project: None, rest: false,
            repeat: None, queued: Vec::new(), queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None,
            legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        }
    }

    #[test]
    fn a_chat_shown_before_the_list_came_is_looked_at_once_it_does() {
        let mut a = crate::tests::app();
        a.select(3);
        assert_eq!(a.folder.looked, None, "its folder is not known yet");
        a.sessions = vec![chat(3, "/p")];
        a.look_once_known();
        assert_eq!(a.folder.looked, Some(3));
    }

    #[test]
    fn a_folder_that_went_is_shown_for_its_chat_until_it_moves() {
        let mut a = crate::tests::app();
        a.sessions = vec![chat(1, "/gone/wt"), chat(2, "/srv")];
        a.select(1);
        a.on_res(Res::Folder { id: 1, cwd: "/gone/wt".into(), remake: Some(true) });
        assert_eq!(a.folder_gone().map(|g| (g.cwd.as_str(), g.remake)), Some(("/gone/wt", true)));
        a.select(2);
        assert_eq!(a.folder_gone(), None, "another chat's");
        a.select(1);
        a.remake_folder();
        assert!(a.moving_folder(), "the service is making it");
        a.on_res(Res::Moved { id: 1, moved: Ok("/gone/wt".into()) });
        assert!(!a.moving_folder() && a.folder_gone().is_none());
        a.on_res(Res::Folder { id: 1, cwd: "/gone/wt".into(), remake: Some(false) });
        a.remake_folder();
        assert!(!a.moving_folder(), "nothing to make it from: only another folder");
        a.move_chat("/srv".into());
        a.on_res(Res::Moved { id: 1, moved: Err("агент работает".into()) });
        assert_eq!((a.status.as_deref(), a.folder_gone().is_some()), (Some("агент работает"), true), "said, the choices stay");
        a.move_chat("/srv".into());
        a.on_res(Res::Moved { id: 1, moved: Ok("/srv".into()) });
        assert_eq!((a.current_info().unwrap().cwd.as_str(), a.folder_gone()), ("/srv", None));
        assert_eq!(a.look_before_saying(1).as_deref(), Some("/srv"));
        a.sessions[0].cwd = "ssh://bs/~/p".into();
        assert_eq!(a.look_before_saying(1), None, "a host's folder is the host's");
    }
}
